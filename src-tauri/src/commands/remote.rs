use std::sync::Arc;

use anandb_core::{BrowseRequest, QueryRequest, SchemaObjectKind, SchemaSnapshot};
use anandb_query::{
    ResultPage,
    worker::{JobStatus, TablePage},
};
use tauri::State;

use crate::error::{AppError, AppErrorCode};
use crate::remote_connections::{
    RemoteConnection, RemoteConnectionRequest, RemoteManager, driver_error,
};

async fn blocking<T: Send + 'static>(
    action: impl FnOnce() -> Result<T, AppError> + Send + 'static,
) -> Result<T, AppError> {
    tauri::async_runtime::spawn_blocking(action)
        .await
        .map_err(|_| {
            AppError::new(
                AppErrorCode::Internal,
                "Remote database task was interrupted",
            )
        })?
}

#[tauri::command]
pub async fn open_remote_connection(
    state: State<'_, Arc<RemoteManager>>,
    request: RemoteConnectionRequest,
) -> Result<RemoteConnection, AppError> {
    let state = Arc::clone(state.inner());
    blocking(move || state.open(request, false)).await
}

#[tauri::command]
pub async fn test_remote_connection(
    state: State<'_, Arc<RemoteManager>>,
    request: RemoteConnectionRequest,
) -> Result<RemoteConnection, AppError> {
    let state = Arc::clone(state.inner());
    blocking(move || state.open(request, true)).await
}

#[tauri::command]
pub async fn list_remote_connections(
    state: State<'_, Arc<RemoteManager>>,
) -> Result<Vec<RemoteConnection>, AppError> {
    let state = Arc::clone(state.inner());
    blocking(move || state.list()).await
}

#[tauri::command]
pub async fn close_remote_connection(
    state: State<'_, Arc<RemoteManager>>,
    id: String,
) -> Result<(), AppError> {
    let state = Arc::clone(state.inner());
    blocking(move || state.close(&id)).await
}

#[tauri::command]
pub async fn get_remote_schema(
    state: State<'_, Arc<RemoteManager>>,
    id: String,
) -> Result<SchemaSnapshot, AppError> {
    let state = Arc::clone(state.inner());
    blocking(move || state.worker(&id)?.schema().map_err(driver_error)).await
}

#[tauri::command]
pub async fn get_remote_definition(
    state: State<'_, Arc<RemoteManager>>,
    id: String,
    namespace: String,
    kind: SchemaObjectKind,
    name: String,
) -> Result<Option<String>, AppError> {
    let state = Arc::clone(state.inner());
    blocking(move || {
        state
            .worker(&id)?
            .definition(namespace, kind, name)
            .map_err(driver_error)
    })
    .await
}

#[tauri::command]
pub async fn start_remote_query(
    state: State<'_, Arc<RemoteManager>>,
    id: String,
    request: QueryRequest,
) -> Result<String, AppError> {
    let state = Arc::clone(state.inner());
    blocking(move || state.worker(&id)?.start(request).map_err(driver_error)).await
}

#[tauri::command]
pub async fn poll_remote_query(
    state: State<'_, Arc<RemoteManager>>,
    id: String,
    job: String,
) -> Result<JobStatus, AppError> {
    let state = Arc::clone(state.inner());
    blocking(move || state.worker(&id)?.status(&job).map_err(driver_error)).await
}

#[tauri::command]
pub async fn cancel_remote_query(
    state: State<'_, Arc<RemoteManager>>,
    id: String,
    job: String,
) -> Result<(), AppError> {
    let state = Arc::clone(state.inner());
    blocking(move || state.worker(&id)?.cancel(&job).map_err(driver_error)).await
}

#[tauri::command]
pub async fn get_remote_result_page(
    state: State<'_, Arc<RemoteManager>>,
    id: String,
    job: String,
    set: usize,
    offset: usize,
    limit: u16,
) -> Result<ResultPage, AppError> {
    let state = Arc::clone(state.inner());
    blocking(move || {
        state
            .worker(&id)?
            .page(&job, set, offset, limit)
            .map_err(driver_error)
    })
    .await
}

#[tauri::command]
pub async fn browse_remote_table(
    state: State<'_, Arc<RemoteManager>>,
    id: String,
    request: BrowseRequest,
) -> Result<TablePage, AppError> {
    let state = Arc::clone(state.inner());
    blocking(move || state.worker(&id)?.browse(request).map_err(driver_error)).await
}
