//! Tauri-only adapter: all potentially blocking SQLite I/O runs off the UI executor.

use std::sync::Arc;
use tauri::{State, WebviewWindow, ipc::Channel};
use tauri_plugin_dialog::DialogExt;

use crate::connections::{ConnectionInfo, ConnectionManager};
use crate::error::{AppError, AppErrorCode};
use anandb_driver_sqlite::{
    SchemaSnapshot,
    browse::{Page, ResultInfo, TableRequest},
    ddl::{CreateTable, CreateTablePlan},
    edit::{EditRequest, EditResult, MAX_EDIT_BYTES},
    schema_change::{SchemaChange, SchemaChangePlan, SchemaMigrationProgress},
};
use anandb_extensions::{Capability, Engine};

#[tauri::command]
pub async fn open_sqlite_connection(
    manager: State<'_, Arc<ConnectionManager>>,
    path: String,
    read_only: bool,
) -> Result<ConnectionInfo, AppError> {
    crate::driver_registry::resolve(Engine::Sqlite, Capability::Connect)?;
    let manager = Arc::clone(manager.inner());
    tauri::async_runtime::spawn_blocking(move || manager.open_existing(path, read_only))
        .await
        .map_err(|_| worker_error())?
}

#[tauri::command]
pub async fn list_sqlite_connections(
    manager: State<'_, Arc<ConnectionManager>>,
) -> Result<Vec<ConnectionInfo>, AppError> {
    let manager = Arc::clone(manager.inner());
    tauri::async_runtime::spawn_blocking(move || manager.list())
        .await
        .map_err(|_| worker_error())?
}

#[tauri::command]
pub async fn close_sqlite_connection(
    manager: State<'_, Arc<ConnectionManager>>,
    id: String,
) -> Result<(), AppError> {
    let manager = Arc::clone(manager.inner());
    tauri::async_runtime::spawn_blocking(move || manager.close(id))
        .await
        .map_err(|_| worker_error())?
}

#[tauri::command]
pub async fn get_sqlite_schema(
    manager: State<'_, Arc<ConnectionManager>>,
    id: String,
) -> Result<SchemaSnapshot, AppError> {
    crate::driver_registry::resolve(Engine::Sqlite, Capability::Browse)?;
    let manager = Arc::clone(manager.inner());
    tauri::async_runtime::spawn_blocking(move || manager.schema(id))
        .await
        .map_err(|_| worker_error())?
}

#[tauri::command]
pub async fn plan_sqlite_create_table(payload: String) -> Result<CreateTablePlan, AppError> {
    crate::driver_registry::resolve(Engine::Sqlite, Capability::DesignSchema)?;
    parse_table_draft(&payload)?
        .plan()
        .map_err(|reason| AppError::new(AppErrorCode::InvalidArgument, reason))
}

#[tauri::command]
pub async fn create_sqlite_table(
    manager: State<'_, Arc<ConnectionManager>>,
    id: String,
    payload: String,
    expected_version: i64,
) -> Result<CreateTablePlan, AppError> {
    crate::driver_registry::resolve(Engine::Sqlite, Capability::DesignSchema)?;
    let draft = parse_table_draft(&payload)?;
    let manager = Arc::clone(manager.inner());
    tauri::async_runtime::spawn_blocking(move || {
        manager
            .worker(&id)?
            .create_table(draft, expected_version)
            .map_err(|reason| AppError::new(AppErrorCode::QueryFailed, reason))
    })
    .await
    .map_err(|_| worker_error())?
}

fn parse_table_draft(payload: &str) -> Result<CreateTable, AppError> {
    if payload.len() > 512 * 1024 {
        return Err(AppError::new(
            AppErrorCode::InvalidArgument,
            "SQLite table draft exceeds 512 KiB",
        ));
    }
    serde_json::from_str(payload)
        .map_err(|_| AppError::new(AppErrorCode::InvalidArgument, "Invalid SQLite table draft"))
}

#[tauri::command]
pub async fn plan_sqlite_schema_change(
    manager: State<'_, Arc<ConnectionManager>>,
    id: String,
    payload: String,
) -> Result<SchemaChangePlan, AppError> {
    let change = parse_schema_change(&payload)?;
    let manager = Arc::clone(manager.inner());
    tauri::async_runtime::spawn_blocking(move || {
        manager
            .worker(&id)?
            .plan_schema_change(change)
            .map_err(|reason| AppError::new(AppErrorCode::InvalidArgument, reason))
    })
    .await
    .map_err(|_| worker_error())?
}

#[tauri::command]
pub async fn commit_sqlite_schema_change(
    window: WebviewWindow,
    manager: State<'_, Arc<ConnectionManager>>,
    id: String,
    operation_id: String,
    payload: String,
    expected_version: i64,
    progress: Channel<SchemaMigrationProgress>,
) -> Result<SchemaChangePlan, AppError> {
    let change = parse_schema_change(&payload)?;
    let worker = manager.worker(&id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let backup = if change.requires_backup() {
            let path = window
                .dialog()
                .file()
                .set_parent(&window)
                .set_title("保存 SQLite 迁移前备份")
                .set_file_name("schema-backup.sqlite")
                .add_filter("SQLite", &["sqlite", "sqlite3", "db"])
                .blocking_save_file()
                .ok_or_else(|| {
                    AppError::new(
                        AppErrorCode::ResultCancelled,
                        "Backup file selection cancelled",
                    )
                })?
                .into_path()
                .map_err(|_| {
                    AppError::new(AppErrorCode::InvalidArgument, "Choose a local backup file")
                })?;
            Some(path)
        } else {
            None
        };
        worker
            .commit_schema_change(
                operation_id,
                change,
                expected_version,
                backup,
                move |event| {
                    let _ = progress.send(event);
                },
            )
            .map_err(|reason| AppError::new(AppErrorCode::QueryFailed, reason))
    })
    .await
    .map_err(|_| worker_error())?
}

fn parse_schema_change(payload: &str) -> Result<SchemaChange, AppError> {
    if payload.len() > 512 * 1024 {
        return Err(AppError::new(
            AppErrorCode::InvalidArgument,
            "SQLite schema change exceeds 512 KiB",
        ));
    }
    serde_json::from_str(payload).map_err(|_| {
        AppError::new(
            AppErrorCode::InvalidArgument,
            "Invalid SQLite schema change",
        )
    })
}

fn worker_error() -> AppError {
    AppError::new(AppErrorCode::Internal, "SQLite connection worker failed")
}

#[tauri::command]
pub async fn start_sqlite_query(
    manager: State<'_, Arc<ConnectionManager>>,
    id: String,
    sql: String,
    timeout_ms: u64,
    capture: Option<bool>,
) -> Result<String, AppError> {
    crate::driver_registry::resolve(Engine::Sqlite, Capability::Query)?;
    manager.start_query(id, sql, timeout_ms, capture.unwrap_or(false))
}
#[tauri::command]
pub async fn poll_sqlite_query(
    manager: State<'_, Arc<ConnectionManager>>,
    id: String,
    job_id: String,
) -> Result<anandb_driver_sqlite::worker::JobSnapshot, AppError> {
    manager.poll_query(id, job_id)
}
#[tauri::command]
pub async fn cancel_sqlite_query(
    manager: State<'_, Arc<ConnectionManager>>,
    id: String,
    job_id: String,
) -> Result<(), AppError> {
    manager.cancel_query(id, job_id)
}

#[tauri::command]
pub async fn open_sqlite_table_result(
    manager: State<'_, Arc<ConnectionManager>>,
    id: String,
    request: TableRequest,
    timeout_ms: u64,
    count_rows: Option<bool>,
) -> Result<ResultInfo, AppError> {
    crate::driver_registry::resolve(Engine::Sqlite, Capability::Browse)?;
    let manager = Arc::clone(manager.inner());
    tauri::async_runtime::spawn_blocking(move || {
        manager.open_table(id, request, timeout_ms, count_rows.unwrap_or(false))
    })
    .await
    .map_err(|_| worker_error())?
}

#[tauri::command]
pub async fn get_sqlite_result_page(
    manager: State<'_, Arc<ConnectionManager>>,
    id: String,
    session_id: String,
    offset: usize,
    limit: usize,
    timeout_ms: u64,
) -> Result<Page, AppError> {
    let manager = Arc::clone(manager.inner());
    tauri::async_runtime::spawn_blocking(move || {
        manager.result_page(id, session_id, offset, limit, timeout_ms)
    })
    .await
    .map_err(|_| worker_error())?
}

#[tauri::command]
pub async fn close_sqlite_result(
    manager: State<'_, Arc<ConnectionManager>>,
    id: String,
    session_id: String,
) -> Result<(), AppError> {
    manager.close_result(id, session_id)
}

#[tauri::command]
pub async fn commit_sqlite_edit(
    manager: State<'_, Arc<ConnectionManager>>,
    id: String,
    session_id: String,
    operation_id: String,
    payload: String,
    timeout_ms: u64,
) -> Result<EditResult, AppError> {
    crate::driver_registry::resolve(Engine::Sqlite, Capability::EditRows)?;
    if payload.len() > MAX_EDIT_BYTES {
        return Err(AppError::new(
            AppErrorCode::InvalidArgument,
            "Edit payload exceeds 1 MiB",
        ));
    }
    let manager = Arc::clone(manager.inner());
    tauri::async_runtime::spawn_blocking(move || {
        let request: EditRequest = serde_json::from_str(&payload).map_err(|_| {
            AppError::new(
                AppErrorCode::InvalidArgument,
                "Invalid structured edit payload",
            )
        })?;
        manager.commit_edit(id, session_id, operation_id, request, timeout_ms)
    })
    .await
    .map_err(|_| {
        AppError::new(
            AppErrorCode::EditUnknown,
            "Commit outcome is uncertain. Verify the database before retrying",
        )
    })?
}

#[tauri::command]
pub async fn cancel_sqlite_edit(
    manager: State<'_, Arc<ConnectionManager>>,
    id: String,
    operation_id: String,
) -> Result<(), AppError> {
    manager.cancel_edit(id, operation_id)
}
