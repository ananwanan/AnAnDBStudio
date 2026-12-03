//! SQLite file and maintenance jobs. Each job owns its connection's worker slot.
mod jobs;
mod maintenance;
mod records;
mod sql_dump;
mod transfer;

pub use jobs::{Status, TaskOutput, TaskRegistry, TaskSnapshot, ToolError, ToolErrorCode};
pub(crate) use jobs::{Task, registry_error};
pub use maintenance::Maintenance;
pub use records::{Conflict, Encoding, Escape, Quote, RecordFormat, RecordOptions};
pub use sql_dump::DumpMode;

use std::{path::PathBuf, sync::Arc};

use rusqlite::Connection;

use crate::browse::Session;

#[derive(Debug)]
pub enum ToolRequest {
    Maintenance(Maintenance),
    Backup(PathBuf),
    Restore(PathBuf),
    ExportTable {
        table: crate::browse::TableRequest,
        columns: Vec<usize>,
        options: RecordOptions,
        path: PathBuf,
    },
    ExportResult {
        session_id: String,
        columns: Vec<usize>,
        options: RecordOptions,
        path: PathBuf,
    },
    ImportRecords {
        table: String,
        columns: Vec<String>,
        conflict: Conflict,
        options: RecordOptions,
        path: PathBuf,
        preview: bool,
    },
    Dump {
        tables: Vec<String>,
        mode: DumpMode,
        path: PathBuf,
    },
    ImportSql(PathBuf),
}

impl ToolRequest {
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            Self::Maintenance(_) => "maintenance",
            Self::Backup(_) => "backup",
            Self::Restore(_) => "restore",
            Self::ExportTable { .. } | Self::ExportResult { .. } => "exportRecords",
            Self::ImportRecords { preview: true, .. } => "preview",
            Self::ImportRecords { .. } => "importRecords",
            Self::Dump { .. } => "dump",
            Self::ImportSql(_) => "importSql",
        }
    }
}

pub(crate) fn run(
    db: &mut Connection,
    request: ToolRequest,
    session: Option<&Session>,
    task: &Arc<Task>,
) -> Result<TaskOutput, ToolError> {
    task.check()?;
    let flag = Arc::clone(task);
    db.progress_handler(1000, Some(move || flag.check().is_err()))?;
    let outcome = match request {
        ToolRequest::Maintenance(operation) => maintenance::maintain(db, operation, task),
        ToolRequest::Backup(path) => maintenance::backup(db, &path, task),
        ToolRequest::Restore(path) => maintenance::restore(db, &path, task),
        ToolRequest::ExportTable {
            table,
            columns,
            options,
            path,
        } => transfer::export_table(db, table, columns, &options, &path, task),
        ToolRequest::ExportResult {
            columns,
            options,
            path,
            ..
        } => transfer::export_result(db, session, columns, &options, &path, task),
        ToolRequest::ImportRecords {
            table,
            columns,
            conflict,
            options,
            path,
            preview,
        } => transfer::import_records(
            db,
            transfer::ImportRecords {
                table,
                columns,
                conflict,
                options,
                path,
                preview,
            },
            task,
        ),
        ToolRequest::Dump { tables, mode, path } => {
            sql_dump::export(db, &tables, mode, &path, task)
        }
        ToolRequest::ImportSql(path) => sql_dump::import(db, &path, task),
    };
    // A successfully committed or published operation stays successful if a
    // cancellation request arrived after its commit point.
    let cleared = db.progress_handler(0, None::<fn() -> bool>);
    match outcome {
        Ok(output) => Ok(output),
        Err(error) => {
            cleared?;
            Err(task.check().err().unwrap_or(error))
        }
    }
}

pub(super) fn writable(db: &Connection) -> Result<(), ToolError> {
    if !db.is_autocommit() {
        return Err(ToolError::invalid(
            "Finish the SQL editor transaction first",
        ));
    }
    let query_only: bool = db.pragma_query_value(None, "query_only", |row| row.get(0))?;
    if db.is_readonly("main")? || query_only {
        return Err(ToolError::invalid("SQLite connection is read-only"));
    }
    let journal: String = db.query_row("PRAGMA main.journal_mode", [], |row| row.get(0))?;
    let synchronous: i64 = db.query_row("PRAGMA main.synchronous", [], |row| row.get(0))?;
    if journal == "off" || journal == "memory" || synchronous == 0 {
        return Err(ToolError::invalid(
            "This operation requires an on-disk rollback journal or WAL with synchronous enabled",
        ));
    }
    Ok(())
}
