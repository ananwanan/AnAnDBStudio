//! Registry and OS credential storage for remote database sessions.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use anandb_core::{ConnectionConfig, DatabaseError, DatabaseInfo, Dialect, ErrorKind};
use anandb_driver_mysql::MySqlConnection;
use anandb_driver_pg::PostgresConnection;
use anandb_query::worker::SessionWorker;
use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppErrorCode};

const MAX_CONNECTIONS: u64 = 8;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RemoteConnectionRequest {
    pub dialect: Dialect,
    pub config: ConnectionConfig,
    pub password: Option<String>,
    pub remember_password: bool,
    pub use_saved_password: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteConnection {
    pub id: String,
    pub config: ConnectionConfig,
    pub info: DatabaseInfo,
    pub connected: bool,
}

struct Entry {
    connection: RemoteConnection,
    worker: Arc<SessionWorker>,
}

#[derive(Default)]
pub struct RemoteManager {
    entries: Mutex<BTreeMap<String, Entry>>,
    next_id: AtomicU64,
    opening: AtomicU64,
    shutting_down: AtomicBool,
}

impl RemoteManager {
    pub fn open(
        &self,
        request: RemoteConnectionRequest,
        test_only: bool,
    ) -> Result<RemoteConnection, AppError> {
        self.open_at(request, test_only, None, ())
    }

    pub fn open_at<T: Send + 'static>(
        &self,
        request: RemoteConnectionRequest,
        test_only: bool,
        route: Option<SocketAddr>,
        guard: T,
    ) -> Result<RemoteConnection, AppError> {
        if self.shutting_down.load(Ordering::Acquire) {
            return Err(shutting_down());
        }
        request.config.validate().map_err(driver_error)?;
        if request
            .password
            .as_ref()
            .is_some_and(|password| password.len() > 4096)
            || (request.use_saved_password && request.password.is_some())
            || (request.remember_password && request.password.is_none())
        {
            return Err(AppError::new(
                AppErrorCode::InvalidArgument,
                "Invalid database credential settings",
            ));
        }
        let reserved = {
            let entries = self.entries.lock().map_err(|_| internal())?;
            self.opening
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |opening| {
                    (opening + (entries.len() as u64) < MAX_CONNECTIONS).then_some(opening + 1)
                })
                .map_err(|_| {
                    AppError::new(
                        AppErrorCode::ConnectionLimitReached,
                        "Maximum number of remote connections reached",
                    )
                })?;
            OpenReservation(&self.opening)
        };
        let mut supplied = request.password;
        if request.use_saved_password {
            supplied = Some(
                credential(request.dialect, &request.config)?
                    .get_password()
                    .map_err(vault_error)?,
            );
        }
        let save = request.remember_password && !test_only;
        let worker_config = request.config.clone();
        let dialect = request.dialect;
        let remember = if save { supplied.clone() } else { None };
        let worker =
            Arc::new(
                SessionWorker::connect_guarded(
                    move || match dialect {
                        Dialect::PostgreSql => Ok(Box::new(PostgresConnection::open(
                            &worker_config,
                            supplied.as_deref(),
                            route,
                        )?)),
                        Dialect::MySql | Dialect::MariaDb => Ok(Box::new(
                            MySqlConnection::open_at(&worker_config, supplied.as_deref(), route)?,
                        )),
                    },
                    guard,
                )
                .map_err(driver_error)?,
            );
        if let Some(password) = remember {
            credential(dialect, &request.config)?
                .set_password(&password)
                .map_err(vault_error)?;
        }
        let id = if test_only {
            String::new()
        } else {
            let value = self
                .next_id
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
                    value.checked_add(1)
                })
                .map_err(|_| internal())?;
            format!("remote-{}", value + 1)
        };
        let connection = RemoteConnection {
            id: id.clone(),
            config: request.config,
            info: worker.info.clone(),
            connected: true,
        };
        if !test_only {
            let mut entries = self.entries.lock().map_err(|_| internal())?;
            if self.shutting_down.load(Ordering::Acquire) {
                return Err(shutting_down());
            }
            entries.insert(
                id,
                Entry {
                    connection: connection.clone(),
                    worker,
                },
            );
        }
        drop(reserved);
        Ok(connection)
    }

    pub fn list(&self) -> Result<Vec<RemoteConnection>, AppError> {
        Ok(self
            .entries
            .lock()
            .map_err(|_| internal())?
            .values()
            .map(|entry| {
                let mut details = entry.connection.clone();
                details.connected = entry.worker.is_connected();
                details
            })
            .collect())
    }

    pub fn close(&self, id: &str) -> Result<(), AppError> {
        let entry = self
            .entries
            .lock()
            .map_err(|_| internal())?
            .remove(id)
            .ok_or_else(missing)?;
        entry.worker.close();
        Ok(())
    }

    pub(crate) fn close_all(&self) -> bool {
        self.shutting_down.store(true, Ordering::Release);
        let entries = match self.entries.lock() {
            Ok(mut entries) => std::mem::take(&mut *entries),
            Err(_) => return false,
        };
        for entry in entries.into_values() {
            entry.worker.close();
        }
        true
    }

    pub fn worker(&self, id: &str) -> Result<Arc<SessionWorker>, AppError> {
        self.entries
            .lock()
            .map_err(|_| internal())?
            .get(id)
            .map(|entry| Arc::clone(&entry.worker))
            .ok_or_else(missing)
    }
}

struct OpenReservation<'a>(&'a AtomicU64);

impl Drop for OpenReservation<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

fn shutting_down() -> AppError {
    AppError::new(AppErrorCode::ConnectionBusy, "Application is closing")
}

fn credential(dialect: Dialect, config: &ConnectionConfig) -> Result<keyring::Entry, AppError> {
    let endpoint = serde_json::to_string(&(
        dialect,
        config.host.to_ascii_lowercase(),
        config.port,
        &config.database,
        &config.username,
    ))
    .map_err(|_| internal())?;
    keyring::Entry::new("AnAnDB Studio Remote Database", &endpoint).map_err(vault_error)
}

fn vault_error(_: keyring::Error) -> AppError {
    AppError::new(
        AppErrorCode::DatabaseOpenFailed,
        "The operating-system credential store is unavailable or has no saved password",
    )
}

pub fn driver_error(error: DatabaseError) -> AppError {
    let code = match error.kind {
        ErrorKind::Busy => AppErrorCode::ConnectionBusy,
        ErrorKind::InvalidArgument | ErrorKind::Limit => AppErrorCode::InvalidArgument,
        ErrorKind::ConnectionFailed => AppErrorCode::DatabaseOpenFailed,
        ErrorKind::Disconnected => AppErrorCode::ConnectionNotFound,
        ErrorKind::Cancelled => AppErrorCode::ResultCancelled,
        ErrorKind::TimedOut => AppErrorCode::ResultTimedOut,
        ErrorKind::QueryFailed => AppErrorCode::QueryFailed,
    };
    AppError::new(code, error.message)
}

fn missing() -> AppError {
    AppError::new(
        AppErrorCode::ConnectionNotFound,
        "Remote connection not found",
    )
}

fn internal() -> AppError {
    AppError::new(
        AppErrorCode::Internal,
        "Remote connection service is unavailable",
    )
}
