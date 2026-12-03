use std::{
    fs::File,
    io::{BufReader, BufWriter},
    path::{Path, PathBuf},
};

use rusqlite::{Connection, TransactionBehavior, limits::Limit, params_from_iter};

use crate::browse::{BrowseCell, BrowseError, Session, Source, Table, TableRequest, table};

use super::{
    Conflict, RecordOptions, Task, TaskOutput, ToolError,
    records::{Cell, RecordsReader, RecordsWriter},
    writable,
};

const DATA_LIMIT: i32 = 512 * 1024;
const MAX_PREVIEW_ROWS: usize = 20;

pub(super) fn bounded<T>(
    db: &Connection,
    run: impl FnOnce() -> Result<T, ToolError>,
) -> Result<T, ToolError> {
    let previous = db.set_limit(Limit::SQLITE_LIMIT_LENGTH, DATA_LIMIT)?;
    let result = run();
    db.set_limit(Limit::SQLITE_LIMIT_LENGTH, previous)?;
    result
}

pub(super) fn new_output(path: &Path) -> Result<tempfile::NamedTempFile, ToolError> {
    let directory = path
        .parent()
        .ok_or_else(|| ToolError::invalid("Choose a local output file"))?;
    Ok(tempfile::NamedTempFile::new_in(directory)?)
}

pub(super) fn publish(
    file: tempfile::NamedTempFile,
    path: &Path,
    task: &Task,
) -> Result<(), ToolError> {
    file.as_file().sync_all()?;
    task.check()?;
    file.persist_noclobber(path).map_err(|error| error.error)?;
    Ok(())
}

pub(super) fn input_file(path: &Path) -> Result<File, ToolError> {
    if !path.metadata()?.is_file() {
        return Err(ToolError::invalid("Choose a local regular file"));
    }
    let file = File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(ToolError::invalid("Choose a local regular file"));
    }
    Ok(file)
}

fn projection(
    all: &[String],
    requested: Vec<usize>,
) -> Result<(Vec<usize>, Vec<String>), ToolError> {
    let indexes = if requested.is_empty() {
        (0..all.len()).collect()
    } else {
        requested
    };
    if indexes.is_empty()
        || indexes.len() > super::records::MAX_FIELDS
        || indexes
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len()
            != indexes.len()
    {
        return Err(ToolError::invalid("Invalid export field count"));
    }
    let names = indexes
        .iter()
        .map(|&index| {
            all.get(index)
                .cloned()
                .ok_or_else(|| ToolError::invalid("Export field is outside the source projection"))
        })
        .collect::<Result<_, _>>()?;
    Ok((indexes, names))
}

pub(super) fn export_table(
    db: &mut Connection,
    request: TableRequest,
    columns: Vec<usize>,
    options: &RecordOptions,
    path: &Path,
    task: &Task,
) -> Result<TaskOutput, ToolError> {
    if !db.is_autocommit() {
        return Err(ToolError::invalid(
            "Finish the SQL editor transaction before exporting",
        ));
    }
    let tx = db.transaction()?;
    let (table, names) = Table::open(&tx, request).map_err(browse_error)?;
    let (indexes, headers) = projection(&names, columns)?;
    let mut file = new_output(path)?;
    let mut writer = RecordsWriter::new(BufWriter::new(file.as_file_mut()), options)?;
    writer.header(&headers)?;
    let mut count = 0;
    bounded(&tx, || {
        table.for_each_row(&tx, |row| {
            task.check()?;
            let cells = indexes
                .iter()
                .map(|&index| row.get_ref(index).map(Cell::from_value))
                .collect::<rusqlite::Result<Vec<_>>>()?;
            writer.record(cells)?;
            count += 1;
            if count % 256 == 0 {
                task.progress(count, None, "rows");
            }
            Ok(())
        })
    })?;
    writer.finish()?;
    tx.commit()?;
    publish(file, path, task)?;
    task.progress(count, Some(count), "rows");
    Ok(TaskOutput {
        rows: count,
        ..TaskOutput::default()
    })
}

fn browse_error(error: BrowseError) -> ToolError {
    ToolError::invalid(error.message)
}

pub(super) fn export_result(
    _db: &mut Connection,
    session: Option<&Session>,
    columns: Vec<usize>,
    options: &RecordOptions,
    path: &Path,
    task: &Task,
) -> Result<TaskOutput, ToolError> {
    let Some(session) = session else {
        return Err(ToolError::invalid(
            "The source result is no longer available",
        ));
    };
    let Source::Snapshot(snapshot) = &session.source else {
        return Err(ToolError::invalid(
            "Use the table export operation for table sessions",
        ));
    };
    let (indexes, headers) = projection(&session.info.columns, columns)?;
    let mut file = new_output(path)?;
    let mut writer = RecordsWriter::new(BufWriter::new(file.as_file_mut()), options)?;
    writer.header(&headers)?;
    let mut count = 0;
    while count < snapshot.len() {
        task.check()?;
        let page = snapshot
            .page(count, session.info.max_page_size, &|| Ok(()))
            .map_err(browse_error)?;
        for row in page.rows {
            let fields = indexes.iter().map(|&index| match &row[index] {
                BrowseCell::Null => Ok(Cell::Null),
                BrowseCell::Text { value } => Ok(Cell::Text { value: value.clone() }),
                BrowseCell::Integer { value } => Ok(Cell::Integer { value: value.clone() }),
                BrowseCell::Real { value } => Ok(Cell::Real { value: value.clone() }),
                BrowseCell::Blob { value } => Ok(Cell::Blob { value: value.clone() }),
                BrowseCell::TextBytes { value } => Ok(Cell::TextBytes { value: value.clone() }),
                _ => Err(ToolError::invalid("A retained query value is truncated; narrow the SQL projection before exporting")),
            }).collect::<Result<Vec<_>, _>>()?;
            writer.record(fields)?;
            count += 1;
        }
        task.progress(count as u64, Some(snapshot.len() as u64), "rows");
    }
    writer.finish()?;
    publish(file, path, task)?;
    Ok(TaskOutput {
        rows: count as u64,
        ..TaskOutput::default()
    })
}

pub(super) struct ImportRecords {
    pub table: String,
    pub columns: Vec<String>,
    pub conflict: Conflict,
    pub options: RecordOptions,
    pub path: PathBuf,
    pub preview: bool,
}

pub(super) fn import_records(
    db: &mut Connection,
    spec: ImportRecords,
    task: &Task,
) -> Result<TaskOutput, ToolError> {
    let file = input_file(&spec.path)?;
    let total = file.metadata()?.len();
    let mut reader = RecordsReader::new(BufReader::new(file), &spec.options)?;
    let first = reader
        .read()
        .map_err(|error| error.at_row(1))?
        .ok_or_else(|| ToolError::invalid("Input file contains no records"))?;
    let headers = if spec.options.header {
        first
            .iter()
            .enumerate()
            .map(|(index, value)| display(value).unwrap_or_else(|| format!("Column {}", index + 1)))
            .collect()
    } else {
        (1..=first.len())
            .map(|index| format!("Column {index}"))
            .collect()
    };
    let width = first.len();
    let first = (!spec.options.header).then_some(first);
    if spec.preview {
        let mut output = TaskOutput {
            columns: headers,
            ..TaskOutput::default()
        };
        for index in 0..MAX_PREVIEW_ROWS {
            task.check()?;
            let next = if index == 0 && first.is_some() {
                first.clone()
            } else {
                reader.read().map_err(|error| {
                    error.at_row(index as u64 + 1 + u64::from(spec.options.header))
                })?
            };
            let Some(fields) = next else {
                break;
            };
            output.details.push(
                fields
                    .iter()
                    .take(64)
                    .map(|value| {
                        display(value)
                            .unwrap_or_else(|| "NULL".to_owned())
                            .chars()
                            .take(128)
                            .collect()
                    })
                    .collect(),
            );
        }
        output.columns.truncate(64);
        output.rows = output.details.len() as u64;
        task.progress(reader.offset(), Some(total), "bytes");
        return Ok(output);
    }
    writable(db)?;
    // Constraint checks are always enabled for an import. Restore the editor's
    // connection settings after the transaction releases its lock.
    let foreign: bool = db.pragma_query_value(None, "foreign_keys", |row| row.get(0))?;
    let ignore: bool = db.pragma_query_value(None, "ignore_check_constraints", |row| row.get(0))?;
    db.pragma_update(None, "foreign_keys", true)?;
    let restore_checks = |db: &Connection| -> Result<(), ToolError> {
        db.pragma_update(None, "foreign_keys", foreign)?;
        db.pragma_update(None, "ignore_check_constraints", ignore)?;
        Ok(())
    };
    let result = (|| {
        db.pragma_update(None, "ignore_check_constraints", false)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut output = TaskOutput::default();
        {
            let (table, available) = writable_columns(&tx, &spec.table)?;
            let targets = if !spec.columns.is_empty() {
                spec.columns
            } else if spec.options.header {
                headers
            } else {
                available.iter().take(headers.len()).cloned().collect()
            };
            if targets.len() != width || targets.is_empty() {
                return Err(ToolError::invalid(
                    "The file record width and field mapping must match",
                ));
            }
            let mapping: Vec<_> = targets
                .iter()
                .enumerate()
                .filter(|(_, name)| !name.is_empty())
                .collect();
            let mut unique = std::collections::HashSet::new();
            if mapping.is_empty()
                || mapping
                    .iter()
                    .any(|(_, name)| !available.contains(name) || !unique.insert(*name))
            {
                return Err(ToolError::invalid(
                    "Map input fields to distinct writable table columns; omit a field with an empty target",
                ));
            }

            let columns: Vec<_> = mapping
                .iter()
                .map(|(_, name)| table::identifier(name))
                .collect();
            let placeholders: Vec<_> = mapping
                .iter()
                .enumerate()
                .map(|(index, _)| {
                    let flag = index * 2 + 1;
                    let value = flag + 1;
                    format!("CASE WHEN ?{flag} THEN CAST(?{value} AS TEXT) ELSE ?{value} END")
                })
                .collect();
            let resolution = match spec.conflict {
                Conflict::Abort => "ABORT",
                Conflict::Ignore => "IGNORE",
            };
            let sql = format!(
                "INSERT OR {resolution} INTO main.{} ({}) VALUES ({})",
                table::identifier(&table),
                columns.join(", "),
                placeholders.join(", ")
            );
            let mut statement = tx.prepare(&sql)?;
            let mut number = u64::from(spec.options.header);
            let mut first = first;
            loop {
                task.check()?;
                let next = if first.is_some() {
                    first.take()
                } else {
                    reader
                        .read()
                        .map_err(|error| error.at_row(number + 1).at_byte(reader.offset()))?
                };
                let Some(row) = next else {
                    break;
                };
                number += 1;
                if row.len() != targets.len() {
                    return Err(ToolError::invalid(
                        "Input record width differs from field mapping",
                    )
                    .at_row(number));
                }
                let mut bound = Vec::with_capacity(mapping.len() * 2);
                use rusqlite::types::{ToSqlOutput, Value};
                for &(index, _) in &mapping {
                    let value = &row[index];
                    bound.push(ToSqlOutput::Owned(Value::Integer(i64::from(matches!(
                        value,
                        Cell::TextBytes { .. }
                    )))));
                    bound.push(value.bind().map_err(|error| error.at_row(number))?);
                }
                let affected = statement
                    .execute(params_from_iter(bound))
                    .map_err(|error| {
                        ToolError::from(error)
                            .at_row(number)
                            .at_byte(reader.offset())
                    })?;
                output.rows += affected as u64;
                output.skipped += u64::from(affected == 0);
                if number.is_multiple_of(128) {
                    task.progress(reader.offset(), Some(total), "bytes");
                }
            }
        }
        task.check()?;
        tx.commit()?;
        task.progress(reader.offset(), Some(total), "bytes");
        Ok(output)
    })();
    let restored = restore_checks(db);
    match result {
        Ok(output) => Ok(output),
        Err(error) => {
            restored?;
            Err(error)
        }
    }
}

fn display(cell: &Cell) -> Option<String> {
    match cell {
        Cell::Null => None,
        Cell::Text { value } | Cell::Integer { value } | Cell::Real { value } => {
            Some(value.clone())
        }
        Cell::Blob { value } => Some(format!("BLOB ({} bytes)", value.len() / 2)),
        Cell::TextBytes { value } => Some(format!("TEXT ({} raw bytes)", value.len() / 2)),
    }
}

pub(super) fn writable_columns(
    db: &Connection,
    table: &str,
) -> Result<(String, Vec<String>), ToolError> {
    if table.contains('\0')
        || table.len() > 65536
        || table.to_ascii_lowercase().starts_with("sqlite_")
    {
        return Err(ToolError::invalid("Choose an ordinary SQLite table"));
    }
    let (table, kind): (String, String) = db.query_row(
        "SELECT name, type FROM pragma_table_list(?1) WHERE schema = 'main' AND name = ?1 COLLATE NOCASE",
        [table], |row| Ok((row.get(0)?, row.get(1)?)),
    ).map_err(|_| ToolError::invalid("SQLite target table was not found"))?;
    if kind != "table" {
        return Err(ToolError::invalid("Choose an ordinary SQLite table"));
    }
    let mut query = db
        .prepare("SELECT name FROM pragma_table_xinfo(?1, 'main') WHERE hidden = 0 ORDER BY cid")?;
    let columns = query
        .query_map([&table], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    Ok((table, columns))
}
