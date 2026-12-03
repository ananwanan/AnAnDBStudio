use std::{io::Write, path::Path, sync::Arc, thread, time::Duration};

use rusqlite::{
    Connection, OpenFlags,
    backup::{Backup, StepResult},
    types::ValueRef,
};
use serde::Deserialize;

use super::{Task, TaskOutput, ToolError, writable};

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Maintenance {
    Vacuum,
    Analyze,
    Optimize,
    IntegrityCheck,
    QuickCheck,
    ForeignKeyCheck,
    Statistics,
}

impl Maintenance {
    pub fn writes(self) -> bool {
        matches!(self, Self::Vacuum | Self::Analyze | Self::Optimize)
    }
}

pub(super) fn maintain(
    db: &mut Connection,
    operation: Maintenance,
    task: &Task,
) -> Result<TaskOutput, ToolError> {
    if !db.is_autocommit() {
        return Err(ToolError::invalid(
            "Finish the SQL editor transaction first",
        ));
    }
    if operation.writes() {
        writable(db)?;
    }
    let mut output = TaskOutput::default();
    match operation {
        Maintenance::Vacuum => {
            // SQLite authorizes VACUUM's internal ATTACH. This fixed, argument-free
            // statement runs without a custom authorizer on the owning worker.
            use rusqlite::hooks::AuthContext;
            db.authorizer(None::<fn(AuthContext<'_>) -> rusqlite::hooks::Authorization>)?;
            let result = db.execute_batch("VACUUM main");
            crate::query::configure(db)?;
            result?;
        }
        Maintenance::Analyze => db.execute_batch("ANALYZE main")?,
        Maintenance::Optimize => db.execute_batch("PRAGMA main.optimize")?,
        Maintenance::IntegrityCheck => {
            query_report(db, "PRAGMA main.integrity_check(100)", &mut output, task)?
        }
        Maintenance::QuickCheck => {
            query_report(db, "PRAGMA main.quick_check(100)", &mut output, task)?
        }
        Maintenance::ForeignKeyCheck => {
            query_report(db, "PRAGMA main.foreign_key_check", &mut output, task)?
        }
        Maintenance::Statistics => statistics(db, &mut output, task)?,
    }
    Ok(output)
}

fn query_report(
    db: &Connection,
    sql: &str,
    output: &mut TaskOutput,
    task: &Task,
) -> Result<(), ToolError> {
    let mut statement = db.prepare(sql)?;
    let width = statement.column_count();
    output.columns = statement.column_names().map(str::to_owned).collect();
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        task.check()?;
        if output.details.len() == 100 {
            output.skipped = 1;
            break;
        }
        let values = (0..width)
            .map(|index| {
                Ok(match row.get_ref(index)? {
                    ValueRef::Integer(value) => value.to_string(),
                    ValueRef::Text(value) => {
                        String::from_utf8_lossy(&value[..value.len().min(2048)]).into_owned()
                    }
                    _ => String::new(),
                })
            })
            .collect::<rusqlite::Result<_>>()?;
        output.details.push(values);
    }
    output.rows = output.details.len() as u64;
    Ok(())
}

fn statistics(db: &Connection, output: &mut TaskOutput, task: &Task) -> Result<(), ToolError> {
    query_report(db, "
        SELECT 'page_size' AS name, page_size AS bytes_or_value FROM pragma_page_size
        UNION ALL SELECT 'page_count', page_count FROM pragma_page_count
        UNION ALL SELECT 'freelist_count', freelist_count FROM pragma_freelist_count
        UNION ALL SELECT 'journal_mode', journal_mode FROM pragma_journal_mode
        UNION ALL SELECT 'file_bytes', page_size * page_count FROM pragma_page_size, pragma_page_count
        UNION ALL SELECT name, sum(pgsize) FROM main.dbstat GROUP BY name ORDER BY 2 DESC",
        output, task,
    )?;
    let wal_autocheckpoint: i64 =
        db.pragma_query_value(None, "wal_autocheckpoint", |row| row.get(0))?;
    output.details.push(vec![
        "wal_autocheckpoint_pages".to_owned(),
        wal_autocheckpoint.to_string(),
    ]);
    let path = db
        .path()
        .map(|path| std::path::PathBuf::from(format!("{path}-wal")));
    if let Some(path) = path
        && let Ok(metadata) = std::fs::metadata(path)
    {
        output.details.insert(
            0,
            vec!["wal_file_bytes".to_owned(), metadata.len().to_string()],
        );
    }
    Ok(())
}

fn copy_pages(
    source: &Connection,
    destination: &mut Connection,
    task: &Task,
) -> Result<(), ToolError> {
    let backup = Backup::new(source, destination)?;
    loop {
        task.check()?;
        let result = backup.step(128)?;
        let progress = backup.progress();
        let total = progress.pagecount.max(0) as u64;
        let remaining = progress.remaining.max(0) as u64;
        task.progress(total.saturating_sub(remaining), Some(total), "pages");
        match result {
            StepResult::Done => return Ok(()),
            StepResult::More => (),
            _ => thread::sleep(Duration::from_millis(25)),
        }
    }
}

fn verify(db: &Connection) -> Result<(), ToolError> {
    let quick: String = db.query_row("PRAGMA main.quick_check(1)", [], |row| row.get(0))?;
    if quick != "ok" {
        return Err(ToolError::invalid("SQLite verification failed quick_check"));
    }
    Ok(())
}

pub(super) fn backup(
    db: &Connection,
    path: &Path,
    task: &Arc<Task>,
) -> Result<TaskOutput, ToolError> {
    if !db.is_autocommit() {
        return Err(ToolError::invalid(
            "Finish the SQL editor transaction before backup",
        ));
    }
    let dir = path
        .parent()
        .ok_or_else(|| ToolError::invalid("Choose a local file"))?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    let mut destination = Connection::open(file.path())?;
    copy_pages(db, &mut destination, task)?;
    let check = Arc::clone(task);
    destination.progress_handler(1000, Some(move || check.check().is_err()))?;
    verify(&destination)?;
    drop(destination);
    file.flush()?;
    file.as_file().sync_all()?;
    task.check()?;
    file.persist_noclobber(path).map_err(|error| error.error)?;
    Ok(TaskOutput::default())
}

pub(super) fn restore(
    db: &mut Connection,
    path: &Path,
    task: &Arc<Task>,
) -> Result<TaskOutput, ToolError> {
    writable(db)?;
    let mut source = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    source.busy_timeout(Duration::from_millis(100))?;
    let check = Arc::clone(task);
    source.progress_handler(1000, Some(move || check.check().is_err()))?;
    let snapshot = source.transaction()?;
    verify(&snapshot)?;
    copy_pages(&snapshot, db, task)?;
    Ok(TaskOutput::default())
}
