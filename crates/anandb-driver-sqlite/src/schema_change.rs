//! Preview and apply bounded, versioned SQLite schema changes.

use std::sync::atomic::{AtomicBool, Ordering};

use fallible_iterator::FallibleIterator;
use rusqlite::{Batch, Connection, TransactionBehavior};
use serde::{Deserialize, Serialize};

use crate::browse::table::{identifier, schema_version};
use crate::ddl::{ColumnDefinition, render_column, validate_name};
use crate::schema::{SchemaObject, SchemaObjectKind, SchemaSnapshot};

mod sql;
use sql::{qualify_definition, references_name};

#[derive(Debug, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum SchemaChange {
    RenameTable {
        table: String,
        name: String,
    },
    RenameColumn {
        table: String,
        column: String,
        name: String,
    },
    AddColumn {
        table: String,
        column: ColumnDefinition,
    },
    DropColumn {
        table: String,
        column: String,
    },
    DropObject {
        object_kind: SchemaObjectKind,
        name: String,
    },
    DefineObject {
        object_kind: SchemaObjectKind,
        name: String,
        ddl: String,
        replace: bool,
    },
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaChangePlan {
    pub schema_version: i64,
    pub sql: Vec<String>,
    pub affected_objects: Vec<String>,
    pub warnings: Vec<String>,
    pub destructive: bool,
}

type ChangeResult<T> = Result<T, String>;

fn error(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn safe_name(name: &str) -> ChangeResult<()> {
    validate_name(name).map_err(error)?;
    if name.to_ascii_lowercase().starts_with("sqlite_") {
        return Err("SQLite internal object names cannot be changed".into());
    }
    Ok(())
}

fn object<'a>(
    snapshot: &'a SchemaSnapshot,
    kind: SchemaObjectKind,
    name: &str,
) -> ChangeResult<&'a SchemaObject> {
    safe_name(name)?;
    snapshot
        .objects
        .iter()
        .find(|object| object.kind == kind && object.name.eq_ignore_ascii_case(name))
        .ok_or_else(|| format!("SQLite {kind:?} {name:?} does not exist in main"))
}

fn table<'a>(snapshot: &'a SchemaSnapshot, name: &str) -> ChangeResult<&'a SchemaObject> {
    let table = object(snapshot, SchemaObjectKind::Table, name)?;
    if table
        .table_options
        .as_ref()
        .is_some_and(|options| options.table_type == "table")
    {
        Ok(table)
    } else {
        Err("Only ordinary SQLite tables can be changed with the designer".into())
    }
}

fn check_column(table: &SchemaObject, name: &str) -> ChangeResult<()> {
    let column = table
        .columns
        .iter()
        .find(|column| column.name.eq_ignore_ascii_case(name))
        .ok_or_else(|| format!("SQLite column {name:?} does not exist in {:?}", table.name))?;
    if column.hidden == 1 {
        return Err("Hidden virtual table columns cannot be changed".into());
    }
    Ok(())
}

fn dependents(snapshot: &SchemaSnapshot, name: &str) -> Vec<String> {
    snapshot
        .objects
        .iter()
        .filter(|object| {
            !object.name.eq_ignore_ascii_case(name)
                && (object.table_name.eq_ignore_ascii_case(name)
                    || object
                        .foreign_keys
                        .iter()
                        .any(|key| key.target_table.eq_ignore_ascii_case(name))
                    || matches!(
                        object.kind,
                        SchemaObjectKind::View | SchemaObjectKind::Trigger
                    ) && object
                        .ddl
                        .as_deref()
                        .is_some_and(|ddl| references_name(ddl, name)))
        })
        .map(|object| object.name.clone())
        .collect()
}

fn drop_statement(kind: SchemaObjectKind, name: &str) -> String {
    format!("DROP {} main.{};", sql::keyword(kind), identifier(name))
}

impl SchemaChange {
    pub(crate) fn plan(&self, snapshot: &SchemaSnapshot) -> ChangeResult<SchemaChangePlan> {
        let mut plan = SchemaChangePlan {
            schema_version: snapshot.schema_version,
            sql: Vec::new(),
            affected_objects: Vec::new(),
            warnings: Vec::new(),
            destructive: false,
        };
        let name = match self {
            Self::RenameTable {
                table: source,
                name,
            } => {
                table(snapshot, source)?;
                safe_name(name)?;
                plan.sql.push(format!(
                    "ALTER TABLE main.{} RENAME TO {};",
                    identifier(source),
                    identifier(name)
                ));
                plan.affected_objects.push(name.clone());
                source
            }
            Self::RenameColumn {
                table: source,
                column,
                name,
            } => {
                check_column(table(snapshot, source)?, column)?;
                validate_name(name).map_err(error)?;
                plan.sql.push(format!(
                    "ALTER TABLE main.{} RENAME COLUMN {} TO {};",
                    identifier(source),
                    identifier(column),
                    identifier(name)
                ));
                source
            }
            Self::AddColumn {
                table: source,
                column,
            } => {
                let table = table(snapshot, source)?;
                if table
                    .columns
                    .iter()
                    .any(|entry| entry.name.eq_ignore_ascii_case(&column.name))
                {
                    return Err("A column with that name already exists".into());
                }
                if column.unique {
                    return Err("SQLite ADD COLUMN cannot add UNIQUE. Create an index after adding the column.".into());
                }
                let definition = render_column(
                    column,
                    table
                        .table_options
                        .as_ref()
                        .is_some_and(|options| options.strict),
                    false,
                )
                .map_err(error)?;
                plan.sql.push(format!(
                    "ALTER TABLE main.{} ADD COLUMN {definition};",
                    identifier(source)
                ));
                source
            }
            Self::DropColumn {
                table: source,
                column,
            } => {
                check_column(table(snapshot, source)?, column)?;
                if snapshot.objects.iter().any(|entry| {
                    entry.foreign_keys.iter().any(|key| {
                        key.target_table.eq_ignore_ascii_case(source)
                            && key
                                .target_column
                                .as_deref()
                                .is_some_and(|target| target.eq_ignore_ascii_case(column))
                    })
                }) {
                    return Err("Another foreign key references this column".into());
                }
                plan.sql.push(format!(
                    "ALTER TABLE main.{} DROP COLUMN {};",
                    identifier(source),
                    identifier(column)
                ));
                plan.destructive = true;
                plan.warnings.push("All stored values in the column will be deleted. SQLite rejects the change if the column is still used by a constraint, index, view or trigger.".into());
                source
            }
            Self::DropObject { object_kind, name } => {
                let target = object(snapshot, *object_kind, name)?;
                if *object_kind == SchemaObjectKind::Table {
                    table(snapshot, name)?;
                    if snapshot.objects.iter().any(|entry| {
                        !entry.name.eq_ignore_ascii_case(name)
                            && entry
                                .foreign_keys
                                .iter()
                                .any(|key| key.target_table.eq_ignore_ascii_case(name))
                    }) {
                        return Err("Another table references this table with a foreign key".into());
                    }
                    if snapshot.objects.iter().any(|entry| {
                        matches!(
                            entry.kind,
                            SchemaObjectKind::View | SchemaObjectKind::Trigger
                        ) && !entry.table_name.eq_ignore_ascii_case(name)
                            && entry
                                .ddl
                                .as_deref()
                                .is_some_and(|ddl| references_name(ddl, name))
                    }) {
                        return Err("A view or trigger depends on this table".into());
                    }
                    plan.warnings.push(
                        "All rows and the table's indexes and triggers will be deleted.".into(),
                    );
                } else if target.ddl.is_none() {
                    return Err("The object is managed by an SQLite constraint".into());
                }
                plan.sql.push(drop_statement(*object_kind, name));
                plan.destructive = true;
                name
            }
            Self::DefineObject {
                object_kind,
                name,
                ddl,
                replace,
            } => {
                safe_name(name)?;
                if *object_kind == SchemaObjectKind::Table {
                    return Err("Use the table designer to define tables".into());
                }
                if *replace {
                    let target = object(snapshot, *object_kind, name)?;
                    if target.ddl.is_none() {
                        return Err("The object is managed by an SQLite constraint".into());
                    }
                    plan.sql.push(drop_statement(*object_kind, name));
                    plan.warnings.push(
                        "The existing definition will be replaced in the same transaction.".into(),
                    );
                }
                plan.sql.push(qualify_definition(*object_kind, name, ddl)?);
                name
            }
        };
        plan.affected_objects.push(name.clone());
        plan.affected_objects.extend(dependents(snapshot, name));
        if plan.affected_objects.len() > 1 {
            plan.warnings.push("Review the affected objects for changes to dependent names, constraints and behavior.".into());
        }
        Ok(plan)
    }
}

pub(crate) fn check_writer(connection: &Connection) -> ChangeResult<()> {
    if !connection.is_autocommit() {
        return Err("Finish the SQL editor transaction before changing schema".into());
    }
    let journal: String = connection
        .pragma_query_value(Some("main"), "journal_mode", |row| row.get(0))
        .map_err(error)?;
    let synchronous: i64 = connection
        .pragma_query_value(Some("main"), "synchronous", |row| row.get(0))
        .map_err(error)?;
    let legacy: bool = connection
        .pragma_query_value(None, "legacy_alter_table", |row| row.get(0))
        .map_err(error)?;
    if journal == "off" || journal == "memory" || synchronous == 0 {
        return Err(
            "Schema changes require WAL or a disk rollback journal with synchronous enabled".into(),
        );
    }
    if legacy {
        return Err(
            "Turn off legacy_alter_table for this connection before changing schema".into(),
        );
    }
    Ok(())
}

fn execute_one(connection: &Connection, sql: &str) -> ChangeResult<usize> {
    let mut batch = Batch::new(connection, sql);
    let mut statement = batch
        .next()
        .map_err(error)?
        .ok_or("Missing SQLite statement")?;
    // Check the prepared tail before stepping the statement. SQLite handles semicolons
    // in expressions, strings, comments and complete trigger bodies here.
    if batch.next().map_err(error)?.is_some() {
        return Err("Only one SQLite DDL statement is permitted per step".into());
    }
    statement.execute([]).map_err(error)
}

pub(crate) fn apply_change(
    connection: &mut Connection,
    change: SchemaChange,
    expected_version: i64,
    closed: &AtomicBool,
    cancelled: &AtomicBool,
) -> ChangeResult<SchemaChangePlan> {
    check_writer(connection)?;
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(error)?;
    if schema_version(&transaction).map_err(error)? != expected_version {
        return Err(
            "SQLite schema changed after preview. Refresh the schema and review again.".into(),
        );
    }
    let snapshot = crate::schema::read_schema_snapshot(&transaction).map_err(error)?;
    let plan = change.plan(&snapshot)?;
    let check = || {
        if closed.load(Ordering::Acquire) || cancelled.load(Ordering::Acquire) {
            return Err("Schema change cancelled before commit".to_string());
        }
        Ok(())
    };
    let result: ChangeResult<()> = (|| {
        check()?;
        for step in &plan.sql {
            execute_one(&transaction, step)?;
            check()?;
        }
        Ok(())
    })();
    result?;
    transaction.commit().map_err(error)?;
    Ok(plan)
}

#[cfg(test)]
mod tests;
