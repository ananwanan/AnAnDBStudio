use std::{any::Any, sync::Arc};

use anandb_core::{DatabaseConnection, DatabaseError};
use anandb_driver_pg::{
    PostgresConnection,
    ddl::{DdlPlan, DdlRequest, MAX_DDL_REQUEST_BYTES},
    edit::{EditRequest, EditSummary, MAX_EDIT_BYTES},
};
use anandb_extensions::Capability;
use serde::de::DeserializeOwned;
use tauri::State;

use crate::{
    error::{AppError, AppErrorCode},
    remote_connections::{RemoteManager, driver_error},
};

fn postgres(driver: &mut dyn DatabaseConnection) -> Result<&mut PostgresConnection, DatabaseError> {
    (driver as &mut dyn Any)
        .downcast_mut::<PostgresConnection>()
        .ok_or_else(|| DatabaseError::invalid("This operation requires PostgreSQL"))
}

fn input<T: DeserializeOwned>(payload: &str, maximum: usize) -> Result<T, AppError> {
    if payload.len() > maximum {
        return Err(AppError::new(
            AppErrorCode::InvalidArgument,
            "PostgreSQL request exceeds its size limit",
        ));
    }
    serde_json::from_str(payload).map_err(|_| {
        AppError::new(
            AppErrorCode::InvalidArgument,
            "Invalid PostgreSQL request data",
        )
    })
}

async fn with_worker<T: Send + 'static>(
    state: State<'_, Arc<RemoteManager>>,
    id: String,
    capability: Capability,
    action: impl FnOnce(&mut PostgresConnection) -> Result<T, DatabaseError> + Send + 'static,
) -> Result<T, AppError> {
    let state = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || {
        super::remote::authorized_worker(&state, &id, capability)?
            .call(move |driver| action(postgres(driver)?))
            .map_err(driver_error)
    })
    .await
    .map_err(|_| AppError::new(AppErrorCode::Internal, "PostgreSQL worker interrupted"))?
}

#[tauri::command]
pub async fn plan_postgres_ddl(
    state: State<'_, Arc<RemoteManager>>,
    id: String,
    payload: String,
) -> Result<DdlPlan, AppError> {
    let request: DdlRequest = input(&payload, MAX_DDL_REQUEST_BYTES)?;
    with_worker(state, id, Capability::DesignSchema, move |driver| {
        driver.plan_ddl(&request)
    })
    .await
}

#[tauri::command]
pub async fn apply_postgres_ddl(
    state: State<'_, Arc<RemoteManager>>,
    id: String,
    payload: String,
    reviewed: String,
    confirmed: bool,
) -> Result<DdlPlan, AppError> {
    let request: DdlRequest = input(&payload, MAX_DDL_REQUEST_BYTES)?;
    let plan: DdlPlan = input(&reviewed, MAX_DDL_REQUEST_BYTES)?;
    with_worker(state, id, Capability::DesignSchema, move |driver| {
        driver.apply_ddl(&request, &plan, confirmed)
    })
    .await
}

#[tauri::command]
pub async fn edit_postgres_table(
    state: State<'_, Arc<RemoteManager>>,
    id: String,
    payload: String,
) -> Result<EditSummary, AppError> {
    let request: EditRequest = input(&payload, MAX_EDIT_BYTES)?;
    with_worker(state, id, Capability::EditRows, move |driver| {
        driver.apply_edits(request)
    })
    .await
}
