//! Preview and apply bounded, versioned SQLite schema changes.

use std::path::Path;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Instant;

use fallible_iterator::FallibleIterator;
use rusqlite::{Batch, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};

use crate::browse::table::{identifier, schema_version};
use crate::ddl::{ColumnDefinition, ColumnType, render_column, validate_name};
use crate::schema::{SchemaObject, SchemaObjectKind, SchemaSnapshot};

mod rebuild;
mod sql;
pub(crate) use sql::validate_expression;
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
    ReplaceTableDefinition {
        table: String,
        ddl: String,
    },
    ReorderColumns {
        table: String,
        columns: Vec<String>,
    },
    ChangeColumnType {
        table: String,
        column: String,
        column_type: ColumnType,
    },
    DropColumn {
        table: String,
        column: String,
    },
    DropObject {
        object_kind: SchemaObjectKind,
        name: String,
    },
    DefineIndex {
        name: String,
        table: String,
        terms: Vec<IndexTermDefinition>,
        unique: bool,
        predicate: Option<String>,
        replace: bool,
    },
    DefineObject {
        object_kind: SchemaObjectKind,
        name: String,
        ddl: String,
        replace: bool,
    },
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IndexTermDefinition {
    column: Option<String>,
    expression: Option<String>,
    descending: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaChangePlan {
    pub schema_version: i64,
    pub sql: Vec<String>,
    pub affected_objects: Vec<String>,
    pub warnings: Vec<String>,
    pub destructive: bool,
    pub requires_backup: bool,
    pub definition_before: Option<String>,
    pub definition_after: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "stage", rename_all = "camelCase")]
pub enum SchemaMigrationProgress {
    Backup { completed: u32, total: u32 },
    Applying { completed: usize, total: usize },
    Verifying,
}

pub(crate) struct SchemaMigration<'a> {
    pub backup: Option<&'a Path>,
    pub closed: Arc<AtomicBool>,
    pub cancelled: Arc<AtomicBool>,
    pub deadline: Instant,
    pub progress: &'a dyn Fn(SchemaMigrationProgress),
}

impl SchemaMigration<'_> {
    pub(crate) fn interrupt(&self) -> impl Fn() -> bool + Send + 'static {
        let closed = Arc::clone(&self.closed);
        let cancelled = Arc::clone(&self.cancelled);
        let deadline = self.deadline;
        move || {
            closed.load(Ordering::Acquire)
                || cancelled.load(Ordering::Acquire)
                || Instant::now() >= deadline
        }
    }

    fn check(&self) -> ChangeResult<()> {
        if self.closed.load(Ordering::Acquire) || self.cancelled.load(Ordering::Acquire) {
            return Err("Schema change cancelled before commit".into());
        }
        if Instant::now() >= self.deadline {
            return Err("Schema change exceeded its time limit".into());
        }
        Ok(())
    }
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
        self.plan_internal(snapshot).map(|(plan, _)| plan)
    }

    pub fn requires_backup(&self) -> bool {
        matches!(
            self,
            Self::ReorderColumns { .. }
                | Self::ChangeColumnType { .. }
                | Self::ReplaceTableDefinition { .. }
        )
    }

    fn plan_internal(
        &self,
        snapshot: &SchemaSnapshot,
    ) -> ChangeResult<(SchemaChangePlan, Option<rebuild::RebuildPlan>)> {
        let mut rebuild_plan = None;
        let mut plan = SchemaChangePlan {
            schema_version: snapshot.schema_version,
            sql: Vec::new(),
            affected_objects: Vec::new(),
            warnings: Vec::new(),
            destructive: false,
            requires_backup: false,
            definition_before: None,
            definition_after: None,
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
            Self::ReplaceTableDefinition { table: source, ddl } => {
                rebuild_plan = Some(rebuild::plan(
                    snapshot,
                    table(snapshot, source)?,
                    rebuild::TableDefinitionEdit::Definition(ddl),
                    &mut plan,
                )?);
                source
            }
            Self::ReorderColumns {
                table: source,
                columns,
            } => {
                rebuild_plan = Some(rebuild::plan(
                    snapshot,
                    table(snapshot, source)?,
                    rebuild::TableDefinitionEdit::Reorder(columns),
                    &mut plan,
                )?);
                source
            }
            Self::ChangeColumnType {
                table: source,
                column,
                column_type,
            } => {
                rebuild_plan = Some(rebuild::plan(
                    snapshot,
                    table(snapshot, source)?,
                    rebuild::TableDefinitionEdit::ChangeType {
                        column,
                        sql_type: column_type.sql(),
                    },
                    &mut plan,
                )?);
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
            Self::DefineIndex {
                name,
                table: source,
                terms,
                unique,
                predicate,
                replace,
            } => {
                safe_name(name)?;
                let table = table(snapshot, source)?;
                if !(1..=256).contains(&terms.len()) {
                    return Err("An index needs between 1 and 256 key terms".into());
                }
                if *replace {
                    let target = object(snapshot, SchemaObjectKind::Index, name)?;
                    if target.ddl.is_none() {
                        return Err("The index is managed by an SQLite constraint".into());
                    }
                    plan.sql.push(drop_statement(SchemaObjectKind::Index, name));
                    plan.warnings.push(
                        "The existing index will be replaced in the same transaction.".into(),
                    );
                }
                let terms = terms
                    .iter()
                    .map(|term| {
                        let expression = match (&term.column, &term.expression) {
                            (Some(column), None) => {
                                check_column(table, column)?;
                                identifier(column)
                            }
                            (None, Some(expression)) => {
                                validate_expression(expression).map_err(error)?;
                                format!("(\n{expression}\n)")
                            }
                            _ => {
                                return Err(
                                    "An index term needs one column or one expression".to_owned()
                                );
                            }
                        };
                        Ok(format!(
                            "{expression} {}",
                            if term.descending { "DESC" } else { "ASC" }
                        ))
                    })
                    .collect::<ChangeResult<Vec<_>>>()?;
                let predicate = predicate
                    .as_ref()
                    .map(|predicate| {
                        validate_expression(predicate).map_err(error)?;
                        Ok::<_, String>(format!(" WHERE (\n{predicate}\n)"))
                    })
                    .transpose()?
                    .unwrap_or_default();
                let unique = if *unique { "UNIQUE " } else { "" };
                let index = identifier(name);
                let table = identifier(source);
                let statement = format!(
                    "CREATE {unique}INDEX main.{index} ON {table} ({}){predicate};",
                    terms.join(", ")
                );
                if statement.len() > crate::schema::MAX_METADATA_TEXT_BYTES {
                    return Err("SQLite index definition exceeds 64 KiB".into());
                }
                plan.sql.push(statement);
                plan.affected_objects.push(source.clone());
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
        Ok((plan, rebuild_plan))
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
    let checks_disabled: bool = connection
        .pragma_query_value(None, "ignore_check_constraints", |row| row.get(0))
        .map_err(error)?;
    if checks_disabled {
        return Err(
            "Turn off ignore_check_constraints for this connection before changing schema".into(),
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
    migration: SchemaMigration<'_>,
) -> ChangeResult<SchemaChangePlan> {
    check_writer(connection)?;
    migration.check()?;
    let backed_up_data_version = if change.requires_backup() {
        let path = migration
            .backup
            .ok_or("Choose a backup destination before rebuilding the table")?;
        if schema_version(connection).map_err(error)? != expected_version {
            return Err(
                "SQLite schema changed after preview. Refresh the schema and review again.".into(),
            );
        }
        let data_version: i64 = connection
            .pragma_query_value(Some("main"), "data_version", |row| row.get(0))
            .map_err(error)?;
        let last_report = std::cell::Cell::new(None::<Instant>);
        rebuild::backup_database(connection, path, &migration, |completed, total| {
            if completed == total
                || last_report
                    .get()
                    .is_none_or(|stamp| stamp.elapsed() >= std::time::Duration::from_millis(100))
            {
                (migration.progress)(SchemaMigrationProgress::Backup { completed, total });
                last_report.set(Some(Instant::now()));
            }
        })?;
        Some(data_version)
    } else {
        None
    };

    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(error)?;
    if schema_version(&transaction).map_err(error)? != expected_version {
        return Err(
            "SQLite schema changed after preview. Refresh the schema and review again.".into(),
        );
    }
    if let Some(expected) = backed_up_data_version {
        let current: i64 = transaction
            .pragma_query_value(Some("main"), "data_version", |row| row.get(0))
            .map_err(error)?;
        if current != expected {
            return Err("Database data changed while the backup was running. Rebuild was stopped; the backup file was retained.".into());
        }
    }
    let snapshot = crate::schema::read_schema_snapshot(&transaction).map_err(error)?;
    let (plan, rebuild) = change.plan_internal(&snapshot)?;
    let row_count = rebuild
        .as_ref()
        .map(|rebuild| rebuild.verify_before(&transaction))
        .transpose()?;
    migration.check()?;
    for (completed, step) in plan.sql.iter().enumerate() {
        (migration.progress)(SchemaMigrationProgress::Applying {
            completed,
            total: plan.sql.len(),
        });
        migration.check()?;
        let rows = execute_one(&transaction, step)?;
        if completed == 1
            && let Some((rebuild, expected)) = rebuild.as_ref().zip(row_count)
        {
            rebuild.verify_copy(&transaction, expected, rows)?;
        }
        migration.check()?;
    }
    if let Some(rebuild) = rebuild {
        (migration.progress)(SchemaMigrationProgress::Verifying);
        rebuild.verify_after(&transaction)?;
    }
    if matches!(
        change,
        SchemaChange::DropObject {
            object_kind: SchemaObjectKind::Index,
            ..
        } | SchemaChange::DefineObject {
            object_kind: SchemaObjectKind::Index,
            replace: true,
            ..
        } | SchemaChange::DefineIndex { replace: true, .. }
    ) {
        let violation = transaction
            .query_row("PRAGMA main.foreign_key_check", [], |_| Ok(()))
            .optional()
            .map_err(error)?;
        if violation.is_some() {
            return Err("The index change would leave foreign key violations".into());
        }
    }
    migration.check()?;
    transaction.commit().map_err(error)?;
    Ok(plan)
}

#[cfg(test)]
mod tests;
