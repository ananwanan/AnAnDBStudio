use std::{
    ffi::CString,
    io::{BufRead, BufReader, BufWriter, Write},
    path::Path,
};

use rusqlite::{
    Connection,
    hooks::{AuthAction, AuthContext, Authorization},
};
use serde::Deserialize;

use crate::{browse::table::identifier, schema::MAX_SCHEMA_TEXT_BYTES};

use super::{
    Task, TaskOutput, ToolError,
    records::{Cell, MAX_RECORD_BYTES},
    transfer::{bounded, input_file, new_output, publish, writable_columns},
    writable,
};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum DumpMode {
    Structure,
    Data,
    All,
}

struct Object {
    kind: String,
    name: String,
    table: String,
    ddl: String,
}

pub(super) fn export(
    db: &mut Connection,
    tables: &[String],
    mode: DumpMode,
    path: &Path,
    task: &Task,
) -> Result<TaskOutput, ToolError> {
    if !db.is_autocommit() {
        return Err(ToolError::invalid(
            "Finish the SQL editor transaction before creating a dump",
        ));
    }
    let tx = db.transaction()?;
    let mut objects = Vec::new();
    let mut size = 0;
    {
        let mut query = tx.prepare(r"
            SELECT type, name, tbl_name, sql FROM main.sqlite_schema
            WHERE sql IS NOT NULL AND name NOT LIKE 'sqlite\_%' ESCAPE '\'
            ORDER BY CASE type WHEN 'table' THEN 0 WHEN 'index' THEN 1 WHEN 'view' THEN 2 ELSE 3 END, name"
        )?;
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            task.check()?;
            let object = Object {
                kind: row.get(0)?,
                name: row.get(1)?,
                table: row.get(2)?,
                ddl: row.get(3)?,
            };
            if !tables.is_empty() && !tables.contains(&object.table) {
                continue;
            }
            size += object.ddl.len() + object.name.len() + object.table.len();
            if size > MAX_SCHEMA_TEXT_BYTES
                || objects.len() == 2048
                || object.ddl.len() > MAX_RECORD_BYTES
            {
                return Err(ToolError::invalid(
                    "Dump schema exceeds the metadata budget",
                ));
            }
            objects.push(object);
        }
    }
    if tables.iter().any(|table| {
        !objects
            .iter()
            .any(|object| object.kind == "table" && &object.name == table)
    }) {
        return Err(ToolError::invalid(
            "One of the requested dump tables no longer exists",
        ));
    }
    for table in objects.iter().filter(|object| object.kind == "table") {
        // Virtual modules may rely on shadow tables or extension-specific DDL.
        // Refuse the dump before producing output if this case cannot round-trip.
        writable_columns(&tx, &table.name)?;
    }

    let mut file = new_output(path)?;
    let mut output = BufWriter::new(file.as_file_mut());
    writeln!(
        output,
        "-- AnAnDB Studio SQLite SQL dump; import in a single transaction."
    )?;
    let mut rows = 0;
    if mode != DumpMode::Data {
        for object in objects.iter().filter(|object| object.kind == "table") {
            task.check()?;
            writeln!(output, "{}\n;", object.ddl)?;
        }
    }
    if mode != DumpMode::Structure {
        for object in objects.iter().filter(|object| object.kind == "table") {
            let (_, columns) = writable_columns(&tx, &object.name)?;
            write_rows(&tx, &object.name, columns, &mut output, task, &mut rows)?;
        }
        let has_sequence: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM main.sqlite_schema WHERE type = 'table' AND name = 'sqlite_sequence')",
            [], |row| row.get(0)
        )?;
        if has_sequence {
            let mut sequences = tx.prepare("SELECT name, seq FROM main.sqlite_sequence")?;
            let mut values = sequences.query([])?;
            while let Some(row) = values.next()? {
                task.check()?;
                let name: String = row.get(0)?;
                if !objects
                    .iter()
                    .any(|object| object.kind == "table" && object.name == name)
                {
                    continue;
                }
                let name = Cell::Text { value: name };
                let sequence = Cell::from_value(row.get_ref(1)?);
                write_sequence(&mut output, mode, &name, &sequence)?;
            }
        }
    }
    if mode != DumpMode::Data {
        for object in objects.iter().filter(|object| object.kind != "table") {
            task.check()?;
            writeln!(output, "{}\n;", object.ddl)?;
        }
    }
    output.flush()?;
    drop(output);
    tx.commit()?;
    publish(file, path, task)?;
    task.progress(rows, Some(rows), "rows");
    Ok(TaskOutput {
        rows,
        ..TaskOutput::default()
    })
}

fn write_sequence(
    output: &mut impl Write,
    mode: DumpMode,
    name: &Cell,
    sequence: &Cell,
) -> Result<(), ToolError> {
    if mode == DumpMode::Data {
        if !matches!(sequence, Cell::Integer { .. }) {
            return Err(ToolError::invalid("AUTOINCREMENT state is not an integer"));
        }
        write!(
            output,
            "UPDATE main.sqlite_sequence SET seq = max(coalesce(CAST(seq AS INTEGER), 0), "
        )?;
        sequence.sql_literal(output)?;
        write!(output, ") WHERE name = ")?;
        name.sql_literal(output)?;
        writeln!(output, ";")?;

        write!(output, "INSERT INTO main.sqlite_sequence(name,seq) SELECT ")?;
        name.sql_literal(output)?;
        write!(output, ",")?;
        sequence.sql_literal(output)?;
        write!(
            output,
            " WHERE NOT EXISTS (SELECT 1 FROM main.sqlite_sequence WHERE name = "
        )?;
        name.sql_literal(output)?;
        writeln!(output, ");")?;
    } else {
        write!(output, "DELETE FROM main.sqlite_sequence WHERE name = ")?;
        name.sql_literal(output)?;
        writeln!(output, ";")?;
        write!(
            output,
            "INSERT INTO main.sqlite_sequence(name,seq) VALUES ("
        )?;
        name.sql_literal(output)?;
        write!(output, ",")?;
        sequence.sql_literal(output)?;
        writeln!(output, ");")?;
    }
    Ok(())
}

fn write_rows(
    tx: &Connection,
    table: &str,
    columns: Vec<String>,
    output: &mut impl Write,
    task: &Task,
    count: &mut u64,
) -> Result<(), ToolError> {
    let qualified = format!("main.{}", identifier(table));
    let fields = columns
        .iter()
        .map(|column| identifier(column))
        .collect::<Vec<_>>()
        .join(", ");
    bounded(tx, || {
        let mut query = tx.prepare(&format!("SELECT {fields} FROM {qualified}"))?;
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            task.check()?;
            write!(output, "INSERT INTO {qualified} ({fields}) VALUES(")?;
            for index in 0..columns.len() {
                if index > 0 {
                    write!(output, ",")?;
                }
                Cell::from_value(row.get_ref(index)?).sql_literal(output)?;
            }
            writeln!(output, ");")?;
            *count += 1;
            if count.is_multiple_of(128) {
                task.progress(*count, None, "rows");
            }
        }
        Ok(())
    })
}

pub(super) fn import(
    db: &mut Connection,
    path: &Path,
    task: &Task,
) -> Result<TaskOutput, ToolError> {
    writable(db)?;
    let file = input_file(path)?;
    let total = file.metadata()?.len();
    let foreign: bool = db.pragma_query_value(None, "foreign_keys", |row| row.get(0))?;
    let ignore: bool = db.pragma_query_value(None, "ignore_check_constraints", |row| row.get(0))?;
    db.pragma_update(None, "foreign_keys", true)?;
    let result = (|| {
        db.pragma_update(None, "ignore_check_constraints", false)?;
        db.execute_batch("BEGIN IMMEDIATE; PRAGMA defer_foreign_keys = ON")?;
        db.authorizer(Some(import_authorizer))?;
        let result = consume_sql(db, BufReader::new(file), total, task);
        crate::query::configure(db)?;
        let statements = result?;
        task.check()?;
        db.execute_batch("COMMIT")?;
        Ok(TaskOutput {
            rows: statements,
            ..TaskOutput::default()
        })
    })();
    if result.is_err() && !db.is_autocommit() {
        crate::query::configure(db)?;
        db.execute_batch("ROLLBACK")?;
    }
    let restored = db
        .pragma_update(None, "foreign_keys", foreign)
        .and_then(|()| db.pragma_update(None, "ignore_check_constraints", ignore));
    match result {
        Ok(output) => Ok(output),
        Err(error) => {
            restored?;
            Err(error)
        }
    }
}

fn import_authorizer(context: AuthContext<'_>) -> Authorization {
    let permitted = context
        .database_name
        .is_none_or(|database| database == "main")
        && !matches!(
            context.action,
            AuthAction::Unknown { .. }
                | AuthAction::Pragma { .. }
                | AuthAction::Attach { .. }
                | AuthAction::Detach { .. }
                | AuthAction::Transaction { .. }
                | AuthAction::Savepoint { .. }
                | AuthAction::CreateVtable { .. }
                | AuthAction::DropVtable { .. }
        )
        && !matches!(context.action, AuthAction::Function { function_name } if function_name.eq_ignore_ascii_case("load_extension"));
    if permitted {
        Authorization::Allow
    } else {
        Authorization::Deny
    }
}

fn consume_sql(
    db: &Connection,
    mut reader: impl BufRead,
    total: u64,
    task: &Task,
) -> Result<u64, ToolError> {
    let mut statements = 0;
    let mut offset = 0;
    let mut start = 0;
    let mut fragment = Vec::new();
    let mut checked_semicolons = 0;
    loop {
        task.check()?;
        let available = reader.fill_buf()?;
        if available.is_empty() {
            break;
        }
        let end = available
            .iter()
            .position(|&byte| byte == b';')
            .map_or(available.len(), |index| index + 1);
        let chunk = &available[..end];
        if fragment.len() + chunk.len() > MAX_RECORD_BYTES {
            return Err(ToolError::invalid("SQL statement exceeds 4 MiB")
                .at_byte(start)
                .at_row(statements + 1));
        }
        fragment.extend_from_slice(chunk);
        let separator = chunk.last() == Some(&b';');
        offset += end as u64;
        reader.consume(end);
        if separator {
            checked_semicolons += 1;
            if checked_semicolons > 8192 {
                return Err(
                    ToolError::invalid("Too many semicolons in one SQL statement")
                        .at_byte(start)
                        .at_row(statements + 1),
                );
            }
            let c_string = CString::new(fragment.as_slice())
                .map_err(|_| ToolError::invalid("SQL input contains a NUL byte").at_byte(start))?;
            // SQLite's tokenizer knows trigger body syntax, all quoting forms and
            // comments. The C string is NUL-terminated and lives through this call.
            if unsafe { rusqlite::ffi::sqlite3_complete(c_string.as_ptr()) } != 0 {
                execute(db, &fragment, start, statements + 1)?;
                statements += 1;
                start = offset;
                checked_semicolons = 0;
                fragment.clear();
            }
        }
        task.progress(offset, Some(total), "bytes");
    }
    if !fragment.iter().all(u8::is_ascii_whitespace) {
        execute(db, &fragment, start, statements + 1)?;
        statements += 1;
    }
    Ok(statements)
}

fn execute(db: &Connection, fragment: &[u8], start: u64, number: u64) -> Result<(), ToolError> {
    let sql = std::str::from_utf8(fragment)
        .map_err(|_| ToolError::invalid("SQL file is not valid UTF-8").at_byte(start))?;
    if sql.contains('\0') {
        return Err(ToolError::invalid("SQL input contains a NUL byte").at_byte(start));
    }
    db.execute_batch(sql).map_err(|error| {
        let offset = match &error {
            rusqlite::Error::SqlInputError { offset, .. } if *offset >= 0 => start + *offset as u64,
            _ => start,
        };
        ToolError::from(error).at_byte(offset).at_row(number)
    })
}
