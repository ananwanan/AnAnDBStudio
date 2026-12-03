//! Native file selection and asynchronous SQLite tool IPC.
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use anandb_driver_sqlite::{
    browse::TableRequest,
    tools::{
        Conflict, DumpMode, Maintenance, RecordOptions, TaskRegistry, TaskSnapshot, ToolError,
        ToolErrorCode, ToolRequest,
    },
};
use serde::{Deserialize, Serialize};
use tauri::{State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

use crate::{
    connections::ConnectionManager,
    error::{AppError, AppErrorCode},
};

const MAX_FILE_HANDLES: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    Input,
    Output,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectedFile {
    id: String,
    name: String,
}

#[derive(Default)]
pub struct ToolFiles {
    next_id: AtomicU64,
    entries: Mutex<VecDeque<(String, Mode, PathBuf)>>,
}

impl ToolFiles {
    fn add(&self, path: PathBuf, mode: Mode) -> Result<SelectedFile, AppError> {
        let name = path
            .file_name()
            .ok_or_else(|| invalid("Choose a local file"))?
            .to_string_lossy()
            .into_owned();
        let id = self.next_id.fetch_add(1, Ordering::Relaxed).to_string();
        let mut entries = self
            .entries
            .lock()
            .map_err(|_| invalid("File selection is unavailable"))?;
        if entries.len() == MAX_FILE_HANDLES {
            entries.pop_front();
        }
        entries.push_back((id.clone(), mode, path));
        Ok(SelectedFile { id, name })
    }

    fn resolve(&self, id: &str, mode: Mode) -> Result<PathBuf, AppError> {
        let entries = self
            .entries
            .lock()
            .map_err(|_| invalid("File selection is unavailable"))?;
        entries
            .iter()
            .find(|(key, access, _)| key == id && *access == mode)
            .map(|(_, _, path)| path.clone())
            .ok_or_else(|| invalid("Choose the file again. The selection is no longer available."))
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FileKind {
    Csv,
    Tsv,
    Json,
    JsonLines,
    Sql,
    Database,
}

impl FileKind {
    fn filter(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Self::Csv => ("CSV", &["csv"]),
            Self::Tsv => ("TSV", &["tsv"]),
            Self::Json => ("JSON", &["json"]),
            Self::JsonLines => ("JSON Lines", &["jsonl", "ndjson"]),
            Self::Sql => ("SQLite SQL", &["sql"]),
            Self::Database => ("SQLite", &["sqlite", "sqlite3", "db", "db3", "backup"]),
        }
    }
}

#[tauri::command]
pub async fn pick_sqlite_tool_file(
    window: WebviewWindow,
    files: State<'_, Arc<ToolFiles>>,
    mode: Mode,
    kind: FileKind,
) -> Result<Option<SelectedFile>, AppError> {
    let files = Arc::clone(files.inner());
    tauri::async_runtime::spawn_blocking(move || {
        let (description, extensions) = kind.filter();
        let dialog = window
            .dialog()
            .file()
            .set_parent(&window)
            .add_filter(description, extensions);
        let selected = match mode {
            Mode::Input => dialog
                .set_title("选择 SQLite 工具输入文件")
                .blocking_pick_file(),
            Mode::Output => dialog
                .set_title("保存 SQLite 工具输出文件")
                .set_file_name(format!("anandb-export.{}", extensions[0]))
                .blocking_save_file(),
        };
        selected
            .map(|selected| {
                let path = selected
                    .into_path()
                    .map_err(|_| invalid("Choose a local file"))?;
                files.add(path, mode)
            })
            .transpose()
    })
    .await
    .map_err(|_| AppError::new(AppErrorCode::Internal, "Native file dialog failed"))?
}

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Request {
    Maintenance {
        operation: Maintenance,
    },
    Backup {
        file: String,
    },
    Restore {
        file: String,
    },
    ExportTable {
        file: String,
        table: TableRequest,
        columns: Vec<usize>,
        options: RecordOptions,
    },
    ExportResult {
        file: String,
        session_id: String,
        columns: Vec<usize>,
        options: RecordOptions,
    },
    ImportRecords {
        file: String,
        table: String,
        columns: Vec<String>,
        conflict: Conflict,
        options: RecordOptions,
        preview: bool,
    },
    Dump {
        file: String,
        tables: Vec<String>,
        mode: DumpMode,
    },
    ImportSql {
        file: String,
    },
}

impl Request {
    fn writes(&self) -> bool {
        match self {
            Self::Maintenance { operation } => operation.writes(),
            Self::Restore { .. }
            | Self::ImportSql { .. }
            | Self::ImportRecords { preview: false, .. } => true,
            _ => false,
        }
    }

    fn into_tool(self, files: &ToolFiles) -> Result<ToolRequest, AppError> {
        Ok(match self {
            Self::Maintenance { operation } => ToolRequest::Maintenance(operation),
            Self::Backup { file } => ToolRequest::Backup(files.resolve(&file, Mode::Output)?),
            Self::Restore { file } => ToolRequest::Restore(files.resolve(&file, Mode::Input)?),
            Self::ExportTable {
                file,
                table,
                columns,
                options,
            } => ToolRequest::ExportTable {
                table,
                columns,
                options,
                path: files.resolve(&file, Mode::Output)?,
            },
            Self::ExportResult {
                file,
                session_id,
                columns,
                options,
            } => ToolRequest::ExportResult {
                session_id,
                columns,
                options,
                path: files.resolve(&file, Mode::Output)?,
            },
            Self::ImportRecords {
                file,
                table,
                columns,
                conflict,
                options,
                preview,
            } => ToolRequest::ImportRecords {
                table,
                columns,
                conflict,
                options,
                preview,
                path: files.resolve(&file, Mode::Input)?,
            },
            Self::Dump { file, tables, mode } => ToolRequest::Dump {
                tables,
                mode,
                path: files.resolve(&file, Mode::Output)?,
            },
            Self::ImportSql { file } => ToolRequest::ImportSql(files.resolve(&file, Mode::Input)?),
        })
    }
}

#[tauri::command]
pub async fn start_sqlite_tool(
    manager: State<'_, Arc<ConnectionManager>>,
    files: State<'_, Arc<ToolFiles>>,
    tasks: State<'_, Arc<TaskRegistry>>,
    id: String,
    payload: String,
    confirmed: bool,
    timeout_ms: u64,
) -> Result<String, AppError> {
    if payload.len() > 512 * 1024 {
        return Err(invalid("Tool options exceed 512 KiB"));
    }
    let request: Request =
        serde_json::from_str(&payload).map_err(|_| invalid("Invalid SQLite tool options"))?;
    if request.writes() && !confirmed {
        return Err(invalid("Confirm this SQLite write operation first"));
    }
    let tool = request.into_tool(files.inner())?;
    if let ToolRequest::Restore(path) = tool {
        let manager = Arc::clone(manager.inner());
        let tasks = Arc::clone(tasks.inner());
        return tauri::async_runtime::spawn_blocking(move || {
            manager.start_sqlite_restore(id, path, timeout_ms, tasks)
        })
        .await
        .map_err(|_| AppError::new(AppErrorCode::Internal, "SQLite restore task failed"))?;
    }
    manager
        .worker(&id)?
        .start_tool(tasks.inner(), id, tool, timeout_ms)
        .map_err(tool_error)
}

#[tauri::command]
pub async fn list_sqlite_tools(
    tasks: State<'_, Arc<TaskRegistry>>,
) -> Result<Vec<TaskSnapshot>, AppError> {
    tasks.list().map_err(tool_error)
}

#[tauri::command]
pub async fn cancel_sqlite_tool(
    tasks: State<'_, Arc<TaskRegistry>>,
    job_id: String,
) -> Result<(), AppError> {
    tasks.cancel(&job_id).map_err(tool_error)
}

fn invalid(message: &str) -> AppError {
    AppError::new(AppErrorCode::InvalidArgument, message)
}

pub(crate) fn tool_error(error: ToolError) -> AppError {
    let code = match error.code {
        ToolErrorCode::Invalid => AppErrorCode::InvalidArgument,
        ToolErrorCode::Busy => AppErrorCode::ConnectionBusy,
        ToolErrorCode::Cancelled => AppErrorCode::ResultCancelled,
        ToolErrorCode::TimedOut => AppErrorCode::ResultTimedOut,
        ToolErrorCode::Io | ToolErrorCode::Database => AppErrorCode::QueryFailed,
    };
    AppError::new(code, error.message)
}
