use std::sync::Arc;

use anandb_core::{Dialect, SchemaObjectKind};
use anandb_extensions::Capability;
use serde::{Deserialize, Serialize};
use tauri::State;

use super::remote::authorized_worker;
use crate::{
    error::{AppError, AppErrorCode},
    remote_connections::{RemoteManager, driver_error},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RemoteSchemaSyncRequest {
    source_id: String,
    target_id: String,
    source_namespace: String,
    target_namespace: String,
    object_name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSchemaSyncPreview {
    sql: String,
    transactional: bool,
    warnings: Vec<&'static str>,
}

fn invalid(message: &'static str) -> AppError {
    AppError::new(AppErrorCode::InvalidArgument, message)
}

#[tauri::command]
pub async fn preview_remote_schema_sync(
    manager: State<'_, Arc<RemoteManager>>,
    request: RemoteSchemaSyncRequest,
) -> Result<RemoteSchemaSyncPreview, AppError> {
    if [
        &request.source_id,
        &request.target_id,
        &request.source_namespace,
        &request.target_namespace,
        &request.object_name,
    ]
    .into_iter()
    .any(|name| name.is_empty() || name.len() > 256 || name.contains('\0'))
    {
        return Err(invalid(
            "Invalid synchronization connection, namespace, or object name",
        ));
    }
    let manager = Arc::clone(manager.inner());
    tauri::async_runtime::spawn_blocking(move || plan(&manager, request))
        .await
        .map_err(|_| AppError::new(AppErrorCode::Internal, "Remote schema preview task failed"))?
}

fn plan(
    manager: &RemoteManager,
    request: RemoteSchemaSyncRequest,
) -> Result<RemoteSchemaSyncPreview, AppError> {
    let source = authorized_worker(manager, &request.source_id, Capability::Browse)?;
    let target = authorized_worker(manager, &request.target_id, Capability::Browse)?;
    let dialect = source.info.dialect;
    if dialect != target.info.dialect {
        return Err(invalid(
            "Synchronization requires two connections of the same database engine",
        ));
    }
    if dialect == Dialect::PostgreSql && request.source_namespace != request.target_namespace {
        return Err(invalid(
            "PostgreSQL view previews require matching source and target schema names",
        ));
    }
    let source_catalog = source.schema().map_err(driver_error)?;
    let target_catalog = if request.source_id == request.target_id {
        None
    } else {
        Some(target.schema().map_err(driver_error)?)
    };
    let target_catalog = target_catalog.as_ref().unwrap_or(&source_catalog);
    if !target_catalog
        .namespaces
        .contains(&request.target_namespace)
    {
        return Err(invalid("Target schema does not exist or is inaccessible"));
    }

    let pg = dialect == Dialect::PostgreSql;
    let kind = if pg {
        SchemaObjectKind::View
    } else {
        SchemaObjectKind::Table
    };
    let object = source_catalog
        .objects
        .iter()
        .find(|object| {
            object.namespace == request.source_namespace
                && object.name == request.object_name
                && object.kind == kind
        })
        .ok_or_else(|| {
            invalid("Source object is missing or unsupported by synchronization preview")
        })?;
    let existing = target_catalog.objects.iter().any(|candidate| {
        candidate.namespace == request.target_namespace
            && if pg {
                candidate.name == object.name
            } else {
                candidate.name.eq_ignore_ascii_case(&object.name)
            }
    });
    if existing {
        return Err(invalid("Target already contains an object with that name"));
    }
    if !pg
        && (!object.foreign_keys.is_empty()
            || !object
                .attributes
                .get("engine")
                .is_some_and(|value| value.eq_ignore_ascii_case("InnoDB")))
    {
        return Err(invalid(
            "MySQL and MariaDB previews require an InnoDB table without foreign keys",
        ));
    }
    let definition = source.definition(request.source_namespace, kind, request.object_name)
        .map_err(driver_error)?
        .ok_or_else(|| invalid("The source definition cannot be translated safely under the current session configuration"))?;
    if pg {
        let columns = object
            .columns
            .iter()
            .map(|column| column.name.clone())
            .collect::<Vec<_>>();
        let sql = anandb_driver_pg::schema_sync::create_view_preview(
            &request.target_namespace,
            &object.name,
            &columns,
            &definition,
        )
        .map_err(driver_error)?;
        Ok(RemoteSchemaSyncPreview {
            sql,
            transactional: true,
            warnings: vec![
                "Review referenced tables, functions, and types against the target before executing.",
                "Ownership and grants are assigned by the target session and are not copied.",
            ],
        })
    } else {
        let sql = anandb_driver_mysql::schema_sync::create_table_preview(
            &request.target_namespace,
            &object.name,
            &definition,
        )
        .map_err(driver_error)?;
        Ok(RemoteSchemaSyncPreview {
            sql,
            transactional: false,
            warnings: vec![
                "CREATE TABLE triggers MySQL or MariaDB implicit commits. Run in a separate session.",
                "The preview creates an empty table. Rows, triggers, and privileges are not copied.",
                "Review engine and character-set support and any AUTO_INCREMENT start value on the target.",
            ],
        })
    }
}
