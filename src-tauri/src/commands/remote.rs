use std::sync::Arc;

use anandb_core::{BrowseRequest, Dialect, QueryRequest, SchemaObjectKind, SchemaSnapshot};
use anandb_extensions::{Capability, Engine};
use anandb_query::{
    ResultPage,
    worker::{JobStatus, SessionWorker, TablePage},
};
use tauri::State;

use crate::error::{AppError, AppErrorCode};
use crate::remote_connections::{
    RemoteConnection, RemoteConnectionRequest, RemoteManager, driver_error,
};
use crate::ssh_connections::{SshFiles, SshRequest};

fn extension_engine(dialect: Dialect) -> Engine {
    match dialect {
        Dialect::PostgreSql => Engine::PostgreSql,
        Dialect::MySql => Engine::MySql,
        Dialect::MariaDb => Engine::MariaDb,
    }
}

pub(super) fn authorized_worker(
    manager: &RemoteManager,
    id: &str,
    capability: Capability,
) -> Result<Arc<SessionWorker>, AppError> {
    let worker = manager.worker(id)?;
    crate::driver_registry::resolve(extension_engine(worker.info.dialect), capability)?;
    Ok(worker)
}

async fn connect(
    state: Arc<RemoteManager>,
    files: &SshFiles,
    request: RemoteConnectionRequest,
    ssh: Option<SshRequest>,
    test_only: bool,
) -> Result<RemoteConnection, AppError> {
    let engine = extension_engine(request.dialect);
    crate::driver_registry::resolve(engine, Capability::Connect)?;
    let Some(ssh) = ssh else {
        return blocking(move || state.open(request, test_only)).await;
    };
    crate::driver_registry::resolve(engine, Capability::SshTunnel)?;
    request.config.validate().map_err(driver_error)?;
    let tunnel = ssh
        .connect(
            files,
            request.config.host.clone(),
            request.config.port,
            request.config.connect_timeout_ms,
        )
        .await?;
    let route = tunnel.local_addr();
    blocking(move || state.open_at(request, test_only, Some(route), tunnel)).await
}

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
    files: State<'_, Arc<SshFiles>>,
    request: RemoteConnectionRequest,
    ssh: Option<SshRequest>,
) -> Result<RemoteConnection, AppError> {
    connect(
        Arc::clone(state.inner()),
        files.inner(),
        request,
        ssh,
        false,
    )
    .await
}

#[tauri::command]
pub async fn test_remote_connection(
    state: State<'_, Arc<RemoteManager>>,
    files: State<'_, Arc<SshFiles>>,
    request: RemoteConnectionRequest,
    ssh: Option<SshRequest>,
) -> Result<RemoteConnection, AppError> {
    connect(Arc::clone(state.inner()), files.inner(), request, ssh, true).await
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
    blocking(move || {
        authorized_worker(&state, &id, Capability::Browse)?
            .schema()
            .map_err(driver_error)
    })
    .await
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
        authorized_worker(&state, &id, Capability::Browse)?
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
    blocking(move || {
        authorized_worker(&state, &id, Capability::Query)?
            .start(request)
            .map_err(driver_error)
    })
    .await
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
    blocking(move || {
        authorized_worker(&state, &id, Capability::Browse)?
            .browse(request)
            .map_err(driver_error)
    })
    .await
}
