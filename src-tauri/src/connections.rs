//! Per-process registry for already opened SQLite database handles.
//! Registry locks are never held while waiting for a database worker.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use anandb_driver_sqlite::browse::{BrowseError, BrowseErrorKind, Page, ResultInfo, TableRequest};
use anandb_driver_sqlite::edit::{EditRequest, EditResult};
use anandb_driver_sqlite::{OpenMode, SchemaSnapshot, SqliteDatabase, SqliteError};
use serde::Serialize;

use crate::error::{AppError, AppErrorCode};

const MAX_CONNECTIONS: usize = 32;
const MAX_PATH_CHARS: usize = 8192;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionInfo {
    pub id: String,
    pub path: String,
    pub read_only: bool,
}

struct ManagedConnection {
    worker: Arc<anandb_driver_sqlite::worker::ConnectionWorker>,
    info: ConnectionInfo,
    path: PathBuf,
    closing: bool,
}

struct RestoreReservation {
    registry: Arc<anandb_driver_sqlite::tools::TaskRegistry>,
    job: String,
}

#[derive(Default)]
pub struct ConnectionManager {
    next_id: AtomicU64,
    shutting_down: AtomicBool,
    connections: Mutex<BTreeMap<u64, ManagedConnection>>,
    closed: Condvar,
    restore_paths: Mutex<BTreeMap<PathBuf, RestoreReservation>>,
}

impl ConnectionManager {
    /// Opens an existing file only. Does not create a DB or run user SQL.
    /// Call this function from a blocking worker, not an async executor thread.
    pub fn open_existing(&self, path: String, read_only: bool) -> Result<ConnectionInfo, AppError> {
        if path.trim().is_empty() || path.contains('\0') || path.chars().count() > MAX_PATH_CHARS {
            return Err(AppError::new(
                AppErrorCode::InvalidArgument,
                "A non-empty SQLite file path is required",
            ));
        }

        let mode = if read_only {
            OpenMode::ReadOnly
        } else {
            OpenMode::ReadWrite
        };
        let database = SqliteDatabase::open_existing(path, mode).map_err(|_| {
            AppError::new(
                AppErrorCode::DatabaseOpenFailed,
                "Cannot open the existing SQLite database in the requested mode",
            )
        })?;

        let path = database.path().to_owned();
        let mut restoring = self.restore_paths.lock().map_err(|_| internal_error())?;
        restoring.retain(|_, reservation| {
            reservation
                .registry
                .is_active(&reservation.job)
                .unwrap_or(true)
        });
        if restoring.keys().any(|target| paths_match(target, &path)) {
            return Err(AppError::new(
                AppErrorCode::ConnectionBusy,
                "SQLite backup is being restored to this database",
            ));
        }
        let mut entries = self.connections.lock().map_err(|_| internal_error())?;
        if self.shutting_down.load(Ordering::Acquire) {
            return Err(AppError::new(
                AppErrorCode::ConnectionBusy,
                "The application is shutting down",
            ));
        }
        if entries.len() >= MAX_CONNECTIONS {
            return Err(AppError::new(
                AppErrorCode::ConnectionLimitReached,
                "Maximum number of SQLite connections reached",
            ));
        }

        let id = self
            .next_id
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
                value.checked_add(1)
            })
            .map_err(|_| internal_error())?
            + 1;
        let info = ConnectionInfo {
            id: format!("sqlite-{id}"),
            path: database.path().to_string_lossy().into_owned(),
            read_only,
        };
        entries.insert(
            id,
            ManagedConnection {
                worker: Arc::new(
                    anandb_driver_sqlite::worker::ConnectionWorker::new(database)
                        .map_err(|_| internal_error())?,
                ),
                info: info.clone(),
                path,
                closing: false,
            },
        );
        Ok(info)
    }

    pub fn list(&self) -> Result<Vec<ConnectionInfo>, AppError> {
        let entries = self.connections.lock().map_err(|_| internal_error())?;
        Ok(entries
            .values()
            .filter(|entry| !entry.closing)
            .map(|entry| entry.info.clone())
            .collect())
    }

    pub(crate) fn worker(
        &self,
        id: &str,
    ) -> Result<Arc<anandb_driver_sqlite::worker::ConnectionWorker>, AppError> {
        let number = parse_connection_id(id)?;
        self.connections
            .lock()
            .map_err(|_| internal_error())?
            .get(&number)
            .filter(|entry| !entry.closing)
            .map(|entry| Arc::clone(&entry.worker))
            .ok_or_else(|| {
                AppError::new(
                    AppErrorCode::ConnectionNotFound,
                    "SQLite connection not found",
                )
            })
    }

    pub(crate) fn start_sqlite_restore(
        &self,
        id: String,
        source: PathBuf,
        timeout_ms: u64,
        registry: Arc<anandb_driver_sqlite::tools::TaskRegistry>,
    ) -> Result<String, AppError> {
        use anandb_driver_sqlite::tools::ToolRequest;

        let number = parse_connection_id(&id)?;
        let source = source.canonicalize().map_err(|_| {
            AppError::new(
                AppErrorCode::InvalidArgument,
                "SQLite backup file is unavailable",
            )
        })?;
        let mut restoring = self.restore_paths.lock().map_err(|_| internal_error())?;
        restoring.retain(|_, reservation| {
            reservation
                .registry
                .is_active(&reservation.job)
                .unwrap_or(true)
        });
        let entries = self.connections.lock().map_err(|_| internal_error())?;
        if self.shutting_down.load(Ordering::Acquire) {
            return Err(AppError::new(
                AppErrorCode::ConnectionBusy,
                "The application is shutting down",
            ));
        }
        let entry = entries.get(&number).ok_or_else(|| {
            AppError::new(
                AppErrorCode::ConnectionNotFound,
                "SQLite connection not found",
            )
        })?;
        if !source.is_file() || paths_match(&source, &entry.path) || entry.info.read_only {
            return Err(AppError::new(
                AppErrorCode::InvalidArgument,
                "Restore requires a separate backup file and a writable destination",
            ));
        }
        if entry.closing
            || restoring
                .keys()
                .any(|target| paths_match(target, &entry.path))
            || entries
                .iter()
                .any(|(key, other)| *key != number && paths_match(&other.path, &entry.path))
        {
            return Err(AppError::new(
                AppErrorCode::ConnectionBusy,
                "Close every other connection to the restore destination first",
            ));
        }
        let job = entry
            .worker
            .start_tool(&registry, id, ToolRequest::Restore(source), timeout_ms)
            .map_err(crate::commands::tools::tool_error)?;
        restoring.insert(
            entry.path.clone(),
            RestoreReservation {
                registry,
                job: job.clone(),
            },
        );
        Ok(job)
    }

    pub fn schema(&self, id: String) -> Result<SchemaSnapshot, AppError> {
        self.worker(&id)?.schema().map_err(|error| match error {
            SqliteError::SchemaLimitExceeded(_) => AppError::new(
                AppErrorCode::SchemaTooLarge,
                "SQLite schema is too large for a single metadata response",
            ),
            _ => AppError::new(
                AppErrorCode::SchemaReadFailed,
                "Failed to read SQLite schema metadata; the connection may be busy",
            ),
        })
    }

    pub fn start_query(
        &self,
        id: String,
        sql: String,
        timeout_ms: u64,
        capture: bool,
    ) -> Result<String, AppError> {
        self.worker(&id)?
            .start(sql, timeout_ms, capture)
            .map_err(query_error)
    }
    pub fn poll_query(
        &self,
        id: String,
        job_id: String,
    ) -> Result<anandb_driver_sqlite::worker::JobSnapshot, AppError> {
        self.worker(&id)?.poll(&job_id).map_err(query_error)
    }
    pub fn cancel_query(&self, id: String, job_id: String) -> Result<(), AppError> {
        self.worker(&id)?.cancel(&job_id).map_err(query_error)
    }

    pub fn open_table(
        &self,
        id: String,
        request: TableRequest,
        timeout_ms: u64,
        count_rows: bool,
    ) -> Result<ResultInfo, AppError> {
        self.worker(&id)?
            .open_table_counting(request, timeout_ms, count_rows)
            .map_err(browse_error)
    }

    pub fn result_page(
        &self,
        id: String,
        session_id: String,
        offset: usize,
        limit: usize,
        timeout_ms: u64,
    ) -> Result<Page, AppError> {
        self.worker(&id)?
            .result_page(&session_id, offset, limit, timeout_ms)
            .map_err(browse_error)
    }

    pub fn close_result(&self, id: String, session_id: String) -> Result<(), AppError> {
        self.worker(&id)?
            .close_result(&session_id)
            .map_err(browse_error)
    }

    pub fn commit_edit(
        &self,
        id: String,
        session_id: String,
        operation_id: String,
        request: EditRequest,
        timeout_ms: u64,
    ) -> Result<EditResult, AppError> {
        self.worker(&id)?
            .commit_edit(&session_id, operation_id, request, timeout_ms)
            .map_err(browse_error)
    }

    pub fn cancel_edit(&self, id: String, operation_id: String) -> Result<(), AppError> {
        self.worker(&id)?
            .cancel_edit(&operation_id)
            .map_err(browse_error)
    }

    /// Drain the registry without holding its lock during worker shutdown.
    pub(crate) fn close_all(&self) -> bool {
        self.shutting_down.store(true, Ordering::Release);
        let entries = {
            let Ok(entries) = self.connections.lock() else {
                return false;
            };
            let Ok(mut entries) = self.closed.wait_while(entries, |entries| {
                entries.values().any(|entry| entry.closing)
            }) else {
                return false;
            };
            std::mem::take(&mut *entries)
        };
        let mut succeeded = true;
        for entry in entries.into_values() {
            succeeded &= entry.worker.close().is_ok();
        }
        succeeded
    }

    /// Hide the connection immediately and keep its file reservation until
    /// the worker finishes closing. Restore checks the closing entry too.
    pub fn close(&self, id: String) -> Result<(), AppError> {
        let number = parse_connection_id(&id)?;

        let worker = {
            let mut entries = self.connections.lock().map_err(|_| internal_error())?;
            let entry = entries
                .get_mut(&number)
                .filter(|entry| !entry.closing)
                .ok_or_else(|| {
                    AppError::new(
                        AppErrorCode::ConnectionNotFound,
                        "SQLite connection not found",
                    )
                })?;
            entry.closing = true;
            Arc::clone(&entry.worker)
        };
        let result = worker.close().map_err(|_| {
            AppError::new(
                AppErrorCode::DatabaseCloseFailed,
                "Failed to close SQLite database",
            )
        });
        self.connections
            .lock()
            .map_err(|_| internal_error())?
            .remove(&number);
        self.closed.notify_all();
        result
    }
}

fn paths_match(left: &std::path::Path, right: &std::path::Path) -> bool {
    left == right || same_file::is_same_file(left, right).unwrap_or(false)
}

fn parse_connection_id(id: &str) -> Result<u64, AppError> {
    id.strip_prefix("sqlite-")
        .filter(|part| !part.is_empty() && !part.starts_with('0'))
        .and_then(|part| part.parse::<u64>().ok())
        .ok_or_else(|| AppError::new(AppErrorCode::InvalidArgument, "Invalid connection id"))
}

fn browse_error(error: BrowseError) -> AppError {
    let code = match error.kind {
        BrowseErrorKind::Invalid => AppErrorCode::InvalidArgument,
        BrowseErrorKind::Expired => AppErrorCode::ResultExpired,
        BrowseErrorKind::Busy => AppErrorCode::ConnectionBusy,
        BrowseErrorKind::Cancelled => AppErrorCode::ResultCancelled,
        BrowseErrorKind::TimedOut => AppErrorCode::ResultTimedOut,
        BrowseErrorKind::Failed => AppErrorCode::QueryFailed,
        BrowseErrorKind::EditReadOnly => AppErrorCode::EditReadOnly,
        BrowseErrorKind::EditTransactionOpen => AppErrorCode::EditTransactionOpen,
        BrowseErrorKind::EditSchemaChanged => AppErrorCode::EditSchemaChanged,
        BrowseErrorKind::EditRowMissing => AppErrorCode::EditRowMissing,
        BrowseErrorKind::EditRowChanged => AppErrorCode::EditRowChanged,
        BrowseErrorKind::EditAffectedRows => AppErrorCode::EditAffectedRows,
        BrowseErrorKind::EditConstraint => AppErrorCode::EditConstraint,
        BrowseErrorKind::EditBusy => AppErrorCode::EditBusy,
        BrowseErrorKind::EditUnknown => AppErrorCode::EditUnknown,
    };
    AppError::new(code, error.message)
}

fn query_error(message: String) -> AppError {
    AppError::new(AppErrorCode::QueryFailed, message)
}

fn internal_error() -> AppError {
    AppError::new(AppErrorCode::Internal, "Connection manager is unavailable")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct Fixture {
        directory: PathBuf,
        path: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock is valid")
                .as_nanos();
            let directory =
                std::env::temp_dir().join(format!("anandb-m12-{}-{stamp}", std::process::id()));
            fs::create_dir(&directory).unwrap();
            let path = directory.join("sample.sqlite");
            let database = rusqlite::Connection::open(&path).unwrap();
            database
                .execute_batch("CREATE TABLE sample (id INTEGER PRIMARY KEY);")
                .unwrap();
            drop(database);
            Self { directory, path }
        }
        fn path(&self) -> String {
            self.path.to_str().unwrap().to_owned()
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.directory);
        }
    }

    #[test]
    fn open_list_and_close_multiple_handles() {
        let fixture = Fixture::new();
        let registry = ConnectionManager::default();
        let first = registry.open_existing(fixture.path(), true).unwrap();
        let second = registry.open_existing(fixture.path(), false).unwrap();
        assert_ne!(first.id, second.id);
        assert!(first.read_only);
        assert!(!second.read_only);
        assert!(first.path.ends_with("sample.sqlite"));
        assert_eq!(
            registry.list().unwrap(),
            vec![first.clone(), second.clone()]
        );
        registry.close(first.id).unwrap();
        assert_eq!(registry.list().unwrap(), vec![second.clone()]);
        registry.close(second.id).unwrap();
        assert!(registry.list().unwrap().is_empty());
    }

    #[test]
    fn restore_waits_until_other_workers_to_the_same_file_have_closed() {
        use anandb_driver_sqlite::{schema_change::SchemaChange, tools::TaskRegistry};
        use std::{
            sync::mpsc,
            thread,
            time::{Duration, Instant},
        };

        let fixture = Fixture::new();
        let backup = Fixture::new();
        let manager = ConnectionManager::default();
        let draining = manager.open_existing(fixture.path(), false).unwrap();
        let restore = manager.open_existing(fixture.path(), false).unwrap();
        let worker = manager.worker(&draining.id).unwrap();
        let version = worker.schema().unwrap().schema_version;
        let (paused, reached) = mpsc::sync_channel(1);
        let (resume, blocked) = mpsc::sync_channel(1);

        thread::scope(|scope| {
            let migration = scope.spawn(move || {
                worker.commit_schema_change(
                    "close-restore-test".into(),
                    SchemaChange::RenameTable {
                        table: "sample".into(),
                        name: "renamed".into(),
                    },
                    version,
                    None,
                    move |_| {
                        let _ = paused.try_send(());
                        let _ = blocked.recv_timeout(Duration::from_secs(5));
                    },
                )
            });
            reached.recv_timeout(Duration::from_secs(5)).unwrap();
            let closing = scope.spawn(|| manager.close(draining.id.clone()));

            let deadline = Instant::now() + Duration::from_secs(5);
            while manager
                .list()
                .unwrap()
                .iter()
                .any(|entry| entry.id == draining.id)
            {
                assert!(
                    Instant::now() < deadline,
                    "Connection did not start closing"
                );
                thread::yield_now();
            }
            let registry = Arc::new(TaskRegistry::default());
            let result = manager.start_sqlite_restore(
                restore.id.clone(),
                backup.path.clone(),
                1_000,
                Arc::clone(&registry),
            );
            resume.send(()).unwrap();
            closing.join().unwrap().unwrap();
            let _ = migration.join().unwrap();
            assert_eq!(result.unwrap_err().code, AppErrorCode::ConnectionBusy);
            assert!(
                manager
                    .start_sqlite_restore(restore.id.clone(), backup.path.clone(), 1_000, registry)
                    .is_ok()
            );
        });
        manager.close(restore.id).unwrap();
    }

    #[test]
    fn shutdown_drains_handles_and_prevents_new_connections() {
        let fixture = Fixture::new();
        let registry = ConnectionManager::default();
        registry.open_existing(fixture.path(), false).unwrap();
        registry.open_existing(fixture.path(), true).unwrap();

        assert!(registry.close_all());
        assert!(registry.list().unwrap().is_empty());
        assert_eq!(
            registry
                .open_existing(fixture.path(), true)
                .unwrap_err()
                .code,
            AppErrorCode::ConnectionBusy
        );
    }

    #[test]
    fn rejects_invalid_and_already_closed_ids() {
        let fixture = Fixture::new();
        let registry = ConnectionManager::default();
        let info = registry.open_existing(fixture.path(), true).unwrap();
        assert_eq!(
            registry.close("bad-id".to_owned()).unwrap_err().code,
            AppErrorCode::InvalidArgument
        );
        assert_eq!(
            registry.close("sqlite-999".to_owned()).unwrap_err().code,
            AppErrorCode::ConnectionNotFound
        );
        registry.close(info.id.clone()).unwrap();
        assert_eq!(
            registry.close(info.id).unwrap_err().code,
            AppErrorCode::ConnectionNotFound
        );
    }

    #[test]
    fn rejects_missing_files_and_invalid_paths() {
        let fixture = Fixture::new();
        let registry = ConnectionManager::default();
        for path in [String::new(), "   ".to_owned(), "bad\0path".to_owned()] {
            assert_eq!(
                registry.open_existing(path, true).unwrap_err().code,
                AppErrorCode::InvalidArgument
            );
        }
        let missing = fixture.directory.join("missing.sqlite");
        assert_eq!(
            registry
                .open_existing(missing.to_str().unwrap().to_owned(), false)
                .unwrap_err()
                .code,
            AppErrorCode::DatabaseOpenFailed
        );
        assert!(!missing.exists());
        assert!(registry.list().unwrap().is_empty());
    }

    #[test]
    fn schema_uses_open_handle_and_rejects_closed_or_malformed_ids() {
        let fixture = Fixture::new();
        let registry = ConnectionManager::default();
        let info = registry.open_existing(fixture.path(), true).unwrap();
        let schema = registry.schema(info.id.clone()).unwrap();
        assert_eq!(schema.schema, "main");
        assert_eq!(schema.objects[0].name, "sample");
        assert_eq!(schema.objects[0].columns[0].name, "id");
        assert_eq!(
            registry.schema("bad".to_owned()).unwrap_err().code,
            AppErrorCode::InvalidArgument
        );
        registry.close(info.id.clone()).unwrap();
        assert_eq!(
            registry.schema(info.id).unwrap_err().code,
            AppErrorCode::ConnectionNotFound
        );
    }

    #[test]
    fn limits_open_connections_without_leaking_handles() {
        let fixture = Fixture::new();
        let registry = ConnectionManager::default();
        let handles: Vec<_> = (0..MAX_CONNECTIONS)
            .map(|_| registry.open_existing(fixture.path(), true).unwrap())
            .collect();
        assert_eq!(
            registry
                .open_existing(fixture.path(), true)
                .unwrap_err()
                .code,
            AppErrorCode::ConnectionLimitReached
        );
        assert_eq!(registry.list().unwrap().len(), MAX_CONNECTIONS);
        for handle in handles {
            registry.close(handle.id).unwrap();
        }
        assert!(registry.list().unwrap().is_empty());
    }
    #[test]
    fn query_jobs_do_not_hold_registry_and_close_cleans_up() {
        let fixture = Fixture::new();
        let registry = ConnectionManager::default();
        let first = registry.open_existing(fixture.path(), false).unwrap();
        let second = registry.open_existing(fixture.path(), true).unwrap();
        let job = registry.start_query(first.id.clone(), "WITH RECURSIVE a(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM a) SELECT sum(x) FROM a".into(), 300000, false).unwrap();
        assert_eq!(registry.list().unwrap().len(), 2);
        assert!(registry.schema(second.id.clone()).is_ok());
        assert!(
            registry
                .poll_query(first.id.clone(), job.clone())
                .unwrap()
                .result
                .is_none()
        );
        registry.cancel_query(first.id.clone(), job).unwrap();
        registry.close(first.id.clone()).unwrap();
        assert_eq!(
            registry
                .start_query(first.id, "SELECT 1".into(), 1000, false)
                .unwrap_err()
                .code,
            AppErrorCode::ConnectionNotFound
        );
        registry.close(second.id).unwrap();
    }

    #[test]
    fn edits_validate_connection_ownership_and_session_lifetime() {
        use anandb_driver_sqlite::edit::Change;

        let fixture = Fixture::new();
        let registry = ConnectionManager::default();
        let first = registry.open_existing(fixture.path(), false).unwrap();
        let second = registry.open_existing(fixture.path(), false).unwrap();
        let info = registry
            .open_table(
                first.id.clone(),
                TableRequest {
                    schema: "main".into(),
                    table: "sample".into(),
                    sort: None,
                    filter: None,
                },
                5000,
                false,
            )
            .unwrap();
        let request = || EditRequest {
            schema_version: info.editing.as_ref().unwrap().schema_version,
            changes: vec![Change::Insert { values: vec![] }],
        };
        let save =
            |id: String| registry.commit_edit(id, info.id.clone(), "op".into(), request(), 5000);
        assert_eq!(
            save(second.id).unwrap_err().code,
            AppErrorCode::ResultExpired
        );
        assert_eq!(save(first.id.clone()).unwrap().inserted, 1);
        registry
            .close_result(first.id.clone(), info.id.clone())
            .unwrap();
        assert_eq!(
            save(first.id.clone()).unwrap_err().code,
            AppErrorCode::ResultExpired
        );
        registry.close(first.id.clone()).unwrap();
        assert_eq!(
            save(first.id).unwrap_err().code,
            AppErrorCode::ConnectionNotFound
        );
    }
}
