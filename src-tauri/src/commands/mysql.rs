use std::{any::Any, sync::Arc};

use anandb_core::DatabaseConnection;
use anandb_driver_mysql::{
    MySqlConnection,
    ddl::{DdlPlan, DdlRequest},
    edit::{EditRequest, EditSummary, MAX_EDIT_BYTES},
};
use anandb_extensions::Capability;
use serde::de::DeserializeOwned;
use tauri::State;

use crate::{
    error::{AppError, AppErrorCode},
    remote_connections::{RemoteManager, driver_error},
};

use super::remote::authorized_worker;

const MAX_DDL_REQUEST_BYTES: usize = 1024 * 1024;

fn mysql(
    driver: &mut dyn DatabaseConnection,
) -> Result<&mut MySqlConnection, anandb_core::DatabaseError> {
    (driver as &mut dyn Any)
        .downcast_mut::<MySqlConnection>()
        .ok_or_else(|| {
            anandb_core::DatabaseError::invalid("This operation requires MySQL or MariaDB")
        })
}

fn input<T: DeserializeOwned>(payload: &str, maximum: usize) -> Result<T, AppError> {
    if payload.len() > maximum {
        return Err(AppError::new(
            AppErrorCode::InvalidArgument,
            "MySQL request exceeds its size limit",
        ));
    }
    serde_json::from_str(payload)
        .map_err(|_| AppError::new(AppErrorCode::InvalidArgument, "Invalid MySQL request data"))
}

async fn with_worker<T: Send + 'static>(
    state: State<'_, Arc<RemoteManager>>,
    id: String,
    capability: Capability,
    action: impl FnOnce(&mut MySqlConnection) -> Result<T, anandb_core::DatabaseError> + Send + 'static,
) -> Result<T, AppError> {
    let state = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || {
        authorized_worker(&state, &id, capability)?
            .call(move |driver| action(mysql(driver)?))
            .map_err(driver_error)
    })
    .await
    .map_err(|_| AppError::new(AppErrorCode::Internal, "MySQL worker interrupted"))?
}

#[tauri::command]
pub async fn plan_mysql_ddl(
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
pub async fn apply_mysql_ddl(
    state: State<'_, Arc<RemoteManager>>,
    id: String,
    payload: String,
    confirmed: bool,
) -> Result<DdlPlan, AppError> {
    let request: DdlRequest = input(&payload, MAX_DDL_REQUEST_BYTES)?;
    with_worker(state, id, Capability::DesignSchema, move |driver| {
        driver.apply_ddl(request, confirmed)
    })
    .await
}

#[tauri::command]
pub async fn edit_mysql_table(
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
