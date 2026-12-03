use std::{
    any::Any,
    collections::{BTreeSet, VecDeque},
    fs::File,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use anandb_core::{DatabaseConnection, DatabaseError, Dialect, SchemaObjectKind};
use anandb_driver_mysql::MySqlConnection;
use anandb_driver_pg::PostgresConnection;
use anandb_extensions::Capability;
use serde::Serialize;
use tauri::{State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

use super::remote::authorized_worker;
use crate::{
    error::{AppError, AppErrorCode},
    remote_connections::{RemoteManager, driver_error},
    remote_import::{Row, check_batch, parse, valid_column},
};

const MAX_BATCHES: usize = 4;
const PREVIEW_LIFETIME: Duration = Duration::from_secs(600);

#[derive(Default)]
pub struct RemoteImports {
    batches: Mutex<VecDeque<PreparedBatch>>,
}

struct PreparedBatch {
    id: String,
    connection_id: String,
    namespace: String,
    table: String,
    definition: String,
    rows: Vec<Row>,
    expires: Instant,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreview {
    id: String,
    name: String,
    columns: Vec<String>,
    rows: usize,
}

#[tauri::command]
pub async fn preview_remote_jsonl(
    window: WebviewWindow,
    state: State<'_, Arc<RemoteManager>>,
    imports: State<'_, Arc<RemoteImports>>,
    id: String,
    namespace: String,
    table: String,
) -> Result<Option<ImportPreview>, AppError> {
    if !valid_column(&namespace) || !valid_column(&table) {
        return Err(invalid("Choose an existing remote table"));
    }
    let worker = authorized_worker(state.inner(), &id, Capability::EditRows)?;
    if !worker.info.capabilities.editable_rows {
        return Err(invalid("This connection does not support data edits"));
    }
    let imports = Arc::clone(imports.inner());
    tauri::async_runtime::spawn_blocking(move || {
        let selected = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("选择要导入的 JSON Lines 文件")
            .add_filter("JSON Lines", &["jsonl", "ndjson"])
            .blocking_pick_file();
        let Some(selected) = selected else {
            return Ok(None);
        };
        let path = selected
            .into_path()
            .map_err(|_| invalid("Choose a local JSON Lines file"))?;
        if !path.metadata().is_ok_and(|metadata| metadata.is_file()) {
            return Err(invalid("Choose a local regular file"));
        }
        let file = File::open(&path)
            .map_err(|_| invalid("Could not open the selected JSON Lines file"))?;
        if !file.metadata().is_ok_and(|metadata| metadata.is_file()) {
            return Err(invalid("Choose a local regular file"));
        }
        let rows = parse(file, worker.info.dialect).map_err(driver_error)?;
        let name = path
            .file_name()
            .ok_or_else(|| invalid("Choose a local file"))?
            .to_string_lossy()
            .into_owned();
        let target_namespace = namespace.clone();
        let target = table.clone();
        let definition = worker
            .call(move |driver| {
                driver.definition(&target_namespace, SchemaObjectKind::Table, &target)
            })
            .map_err(driver_error)?
            .ok_or_else(|| invalid("Could not review the remote table definition"))?;
        check_batch(&rows, &definition).map_err(driver_error)?;

        let mut names = BTreeSet::new();
        for row in &rows {
            for name in row.keys() {
                names.insert(name.to_owned());
                if names.len() > 256 {
                    return Err(invalid(
                        "JSON Lines cannot reference more than 256 different columns",
                    ));
                }
            }
        }
        let id_token = uuid::Uuid::new_v4().to_string();
        let preview = ImportPreview {
            id: id_token.clone(),
            name,
            columns: names.into_iter().collect(),
            rows: rows.len(),
        };
        let mut batches = imports.batches.lock().map_err(|_| task_error())?;
        let now = Instant::now();
        batches.retain(|batch| batch.expires > now);
        if batches.len() == MAX_BATCHES {
            batches.pop_front();
        }
        batches.push_back(PreparedBatch {
            id: id_token,
            connection_id: id,
            namespace,
            table,
            definition,
            rows,
            expires: now + PREVIEW_LIFETIME,
        });
        Ok(Some(preview))
    })
    .await
    .map_err(|_| task_error())?
}

#[tauri::command]
pub async fn apply_remote_jsonl(
    state: State<'_, Arc<RemoteManager>>,
    imports: State<'_, Arc<RemoteImports>>,
    id: String,
    preview_id: String,
    confirmed: bool,
) -> Result<u32, AppError> {
    if !confirmed {
        return Err(invalid("Confirm the JSON Lines import before writing"));
    }
    let worker = authorized_worker(state.inner(), &id, Capability::EditRows)?;
    let batch = {
        let mut batches = imports.batches.lock().map_err(|_| task_error())?;
        let now = Instant::now();
        batches.retain(|batch| batch.expires > now);
        let index = batches
            .iter()
            .position(|batch| batch.id == preview_id && batch.connection_id == id)
            .ok_or_else(|| invalid("Preview expired or belongs to another connection"))?;
        batches.remove(index).ok_or_else(task_error)?
    };
    tauri::async_runtime::spawn_blocking(move || {
        worker
            .call(move |driver| apply(driver, batch))
            .map_err(driver_error)
    })
    .await
    .map_err(|_| task_error())?
}

fn apply(driver: &mut dyn DatabaseConnection, batch: PreparedBatch) -> Result<u32, DatabaseError> {
    let PreparedBatch {
        namespace,
        table,
        definition: expected_definition,
        rows,
        ..
    } = batch;
    match driver.info().dialect {
        Dialect::PostgreSql => {
            use anandb_driver_pg::edit::{EditRequest, RowChange};
            let pg = (driver as &mut dyn Any)
                .downcast_mut::<PostgresConnection>()
                .ok_or_else(|| DatabaseError::invalid("PostgreSQL driver is unavailable"))?;
            let changes = rows
                .into_iter()
                .map(|values| RowChange::Insert { values })
                .collect();
            pg.apply_edits(EditRequest {
                namespace,
                table,
                expected_definition,
                changes,
            })
            .map(|result| result.inserted)
        }
        Dialect::MySql | Dialect::MariaDb => {
            use anandb_driver_mysql::edit::{EditRequest, RowChange};
            let mysql = (driver as &mut dyn Any)
                .downcast_mut::<MySqlConnection>()
                .ok_or_else(|| DatabaseError::invalid("MySQL driver is unavailable"))?;
            let changes = rows
                .into_iter()
                .map(|values| RowChange::Insert { values })
                .collect();
            mysql
                .apply_edits(EditRequest {
                    namespace,
                    table,
                    expected_definition,
                    changes,
                })
                .map(|result| result.inserted)
        }
    }
}

fn invalid(message: &str) -> AppError {
    AppError::new(AppErrorCode::InvalidArgument, message)
}

fn task_error() -> AppError {
    AppError::new(AppErrorCode::Internal, "Remote import task failed")
}
