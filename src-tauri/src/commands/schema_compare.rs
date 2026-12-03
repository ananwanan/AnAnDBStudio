use std::sync::Arc;

use anandb_driver_sqlite::schema_sync::{SchemaSyncPreview, preview_schema_sync};
use tauri::State;

use crate::{
    connections::ConnectionManager,
    error::{AppError, AppErrorCode},
};

#[tauri::command]
pub async fn preview_sqlite_schema_sync(
    registry: State<'_, Arc<ConnectionManager>>,
    source_id: String,
    target_id: String,
    include_index_removals: bool,
) -> Result<SchemaSyncPreview, AppError> {
    if source_id == target_id {
        return Err(AppError::new(
            AppErrorCode::InvalidArgument,
            "Select two different connections",
        ));
    }
    let registry = Arc::clone(registry.inner());
    tauri::async_runtime::spawn_blocking(move || {
        let source = registry.schema(source_id)?;
        let target = registry.schema(target_id)?;
        preview_schema_sync(&source, &target, include_index_removals)
            .map_err(|message| AppError::new(AppErrorCode::InvalidArgument, message))
    })
    .await
    .map_err(|_| AppError::new(AppErrorCode::Internal, "Schema compare task failed"))?
}
