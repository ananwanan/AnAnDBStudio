//! Transactional PostgreSQL DDL planning for reviewed structured operations.

use anandb_core::{DatabaseError, ErrorKind, MAX_SQL_BYTES};
use serde::{Deserialize, Serialize};
use tokio_postgres::{Client, GenericClient};

use crate::{query_error, schema};

pub const MAX_DDL_REQUEST_BYTES: usize = 512 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DdlRequest {
    pub namespace: String,
    pub change: Change,
}

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Change {
    CreateSchema,
    DropSchema,
    CreateTable {
        table: String,
        columns: Vec<Column>,
        primary_key: Vec<String>,
    },
    AddColumn {
        table: String,
        column: Column,
    },
    RenameTable {
        table: String,
        name: String,
    },
    RenameColumn {
        table: String,
        column: String,
        name: String,
    },
    DropColumn {
        table: String,
        column: String,
    },
    AlterColumnType {
        table: String,
        column: String,
        column_type: ColumnType,
    },
    SetColumnNullability {
        table: String,
        column: String,
        not_null: bool,
    },
    DropTable {
        table: String,
    },
    CreateIndex {
        table: String,
        name: String,
        columns: Vec<String>,
        unique: bool,
    },
    DropIndex {
        name: String,
    },
    AddPrimaryKey {
        table: String,
        name: String,
        columns: Vec<String>,
    },
    AddUnique {
        table: String,
        name: String,
        columns: Vec<String>,
    },
    AddForeignKey {
        table: String,
        name: String,
        columns: Vec<String>,
        target_namespace: String,
        target_table: String,
        target_columns: Vec<String>,
    },
    DropConstraint {
        table: String,
        name: String,
    },
    CreateView {
        name: String,
        query: String,
    },
    ReplaceView {
        name: String,
        query: String,
    },
    DropView {
        name: String,
    },
    CreateSequence {
        name: String,
    },
    DropSequence {
        name: String,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Column {
    pub name: String,
    pub column_type: ColumnType,
    pub not_null: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ColumnType {
    Boolean,
    Smallint,
    Integer,
    Bigint,
    Numeric,
    Real,
    DoublePrecision,
    Text,
    Bytea,
    Uuid,
    Jsonb,
    Date,
    Time,
    Timestamp,
    Timestamptz,
}

impl ColumnType {
    fn sql(&self) -> &'static str {
        match self {
            Self::Boolean => "boolean",
            Self::Smallint => "smallint",
            Self::Integer => "integer",
            Self::Bigint => "bigint",
            Self::Numeric => "numeric",
            Self::Real => "real",
            Self::DoublePrecision => "double precision",
            Self::Text => "text",
            Self::Bytea => "bytea",
            Self::Uuid => "uuid",
            Self::Jsonb => "jsonb",
            Self::Date => "date",
            Self::Time => "time",
            Self::Timestamp => "timestamp",
            Self::Timestamptz => "timestamptz",
        }
    }
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DdlPlan {
    pub sql: String,
    pub warnings: Vec<String>,
    pub destructive: bool,
    pub target_identity: Option<String>,
}

enum Target<'a> {
    None,
    Schema,
    Relation {
        name: &'a str,
        expected_kinds: &'static str,
    },
}

struct Planned<'a> {
    sql: String,
    target: Target<'a>,
    destructive: bool,
    warning: Option<&'static str>,
}

impl DdlRequest {
    fn build(&self) -> Result<Planned<'_>, DatabaseError> {
        let namespace = checked_identifier(&self.namespace)?;
        let qualify = |name| schema::qualified(&self.namespace, name);
        let relation = |name, expected_kinds| Target::Relation {
            name,
            expected_kinds,
        };
        let alter = |table, clause: String| -> Result<String, DatabaseError> {
            Ok(format!("ALTER TABLE {} {clause}", qualify(table)?))
        };
        let (sql, target, destructive) = match &self.change {
            Change::CreateSchema => (format!("CREATE SCHEMA {namespace}"), Target::None, false),
            Change::DropSchema => (
                format!("DROP SCHEMA {namespace} RESTRICT"),
                Target::Schema,
                true,
            ),
            Change::CreateTable {
                table,
                columns,
                primary_key,
            } => {
                if columns.is_empty()
                    || columns.len() > 128
                    || columns
                        .iter()
                        .map(|column| &column.name)
                        .collect::<std::collections::BTreeSet<_>>()
                        .len()
                        != columns.len()
                {
                    return Err(DatabaseError::invalid(
                        "A PostgreSQL table needs 1–128 distinct columns",
                    ));
                }
                if !primary_key
                    .iter()
                    .all(|key| columns.iter().any(|column| column.name == *key))
                {
                    return Err(DatabaseError::invalid(
                        "Primary key includes an unknown column",
                    ));
                }
                let mut declarations = columns
                    .iter()
                    .map(column_sql)
                    .collect::<Result<Vec<_>, _>>()?;
                if !primary_key.is_empty() {
                    declarations.push(format!("PRIMARY KEY ({})", column_list(primary_key)?));
                }
                (
                    format!(
                        "CREATE TABLE {} ({})",
                        qualify(table)?,
                        declarations.join(", ")
                    ),
                    Target::None,
                    false,
                )
            }
            Change::AddColumn { table, column } => (
                alter(table, format!("ADD COLUMN {}", column_sql(column)?))?,
                relation(table, "rp"),
                false,
            ),
            Change::RenameTable { table, name } => (
                alter(table, format!("RENAME TO {}", checked_identifier(name)?))?,
                relation(table, "rp"),
                false,
            ),
            Change::RenameColumn {
                table,
                column,
                name,
            } => (
                alter(
                    table,
                    format!(
                        "RENAME COLUMN {} TO {}",
                        checked_identifier(column)?,
                        checked_identifier(name)?
                    ),
                )?,
                relation(table, "rp"),
                false,
            ),
            Change::DropColumn { table, column } => (
                alter(
                    table,
                    format!("DROP COLUMN {} RESTRICT", checked_identifier(column)?),
                )?,
                relation(table, "rp"),
                true,
            ),
            Change::AlterColumnType {
                table,
                column,
                column_type,
            } => {
                let clause = format!(
                    "ALTER COLUMN {} TYPE {}",
                    checked_identifier(column)?,
                    column_type.sql()
                );
                (alter(table, clause)?, relation(table, "rp"), false)
            }
            Change::SetColumnNullability {
                table,
                column,
                not_null,
            } => {
                let action = if *not_null {
                    "SET NOT NULL"
                } else {
                    "DROP NOT NULL"
                };
                let clause = format!("ALTER COLUMN {} {action}", checked_identifier(column)?);
                (alter(table, clause)?, relation(table, "rp"), false)
            }
            Change::DropTable { table } => (
                format!("DROP TABLE {} RESTRICT", qualify(table)?),
                relation(table, "rp"),
                true,
            ),
            Change::CreateIndex {
                table,
                name,
                columns,
                unique,
            } => {
                let unique = if *unique { "UNIQUE " } else { "" };
                let sql = format!(
                    "CREATE {unique}INDEX {} ON {} ({})",
                    checked_identifier(name)?,
                    qualify(table)?,
                    column_list(columns)?
                );
                (sql, relation(table, "rpm"), false)
            }
            Change::DropIndex { name } => (
                format!("DROP INDEX {} RESTRICT", qualify(name)?),
                relation(name, "iI"),
                true,
            ),
            Change::AddPrimaryKey {
                table,
                name,
                columns,
            } => {
                let clause = format!(
                    "ADD CONSTRAINT {} PRIMARY KEY ({})",
                    checked_identifier(name)?,
                    column_list(columns)?
                );
                (alter(table, clause)?, relation(table, "rp"), false)
            }
            Change::AddUnique {
                table,
                name,
                columns,
            } => {
                let clause = format!(
                    "ADD CONSTRAINT {} UNIQUE ({})",
                    checked_identifier(name)?,
                    column_list(columns)?
                );
                (alter(table, clause)?, relation(table, "rp"), false)
            }
            Change::AddForeignKey {
                table,
                name,
                columns,
                target_namespace,
                target_table,
                target_columns,
            } => {
                if columns.len() != target_columns.len() {
                    return Err(DatabaseError::invalid(
                        "Foreign key sides must have equal width",
                    ));
                }
                let clause = format!(
                    "ADD CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({})",
                    checked_identifier(name)?,
                    column_list(columns)?,
                    schema::qualified(target_namespace, target_table)?,
                    column_list(target_columns)?
                );
                (alter(table, clause)?, relation(table, "rp"), false)
            }
            Change::DropConstraint { table, name } => (
                alter(
                    table,
                    format!("DROP CONSTRAINT {} RESTRICT", checked_identifier(name)?),
                )?,
                relation(table, "rp"),
                true,
            ),
            Change::CreateView { name, query } | Change::ReplaceView { name, query } => {
                if query.trim().is_empty()
                    || query.len() > MAX_SQL_BYTES / 2
                    || query.contains('\0')
                {
                    return Err(DatabaseError::invalid("Invalid PostgreSQL view query"));
                }
                let (statement, target) = if matches!(self.change, Change::ReplaceView { .. }) {
                    ("CREATE OR REPLACE VIEW", relation(name, "v"))
                } else {
                    ("CREATE VIEW", Target::None)
                };
                (
                    format!("{statement} {} AS\n{query}", qualify(name)?),
                    target,
                    false,
                )
            }
            Change::DropView { name } => (
                format!("DROP VIEW {} RESTRICT", qualify(name)?),
                relation(name, "v"),
                true,
            ),
            Change::CreateSequence { name } => (
                format!("CREATE SEQUENCE {}", qualify(name)?),
                Target::None,
                false,
            ),
            Change::DropSequence { name } => (
                format!("DROP SEQUENCE {} RESTRICT", qualify(name)?),
                relation(name, "S"),
                true,
            ),
        };
        let warning = match &self.change {
            Change::AlterColumnType { .. } => Some(
                "PostgreSQL may rewrite the table and rebuild indexes. Existing values must convert to the new type.",
            ),
            Change::AddColumn { .. } | Change::SetColumnNullability { .. } => {
                Some("New column constraints can require checking existing rows.")
            }
            Change::CreateIndex { .. }
            | Change::AddPrimaryKey { .. }
            | Change::AddUnique { .. } => Some(
                "PostgreSQL can scan the complete table and prevent concurrent writes while building the index.",
            ),
            Change::AddForeignKey { .. } => {
                Some("PostgreSQL checks existing references and locks the referenced table.")
            }
            Change::ReplaceView { .. } => Some(
                "Existing callers will observe the revised view query. PostgreSQL enforces the existing output contract.",
            ),
            _ => None,
        };
        Ok(Planned {
            sql,
            target,
            destructive,
            warning,
        })
    }
}

fn checked_identifier(name: &str) -> Result<String, DatabaseError> {
    if name.is_empty() || name.len() > 63 || name.contains('\0') {
        return Err(DatabaseError::invalid(
            "A PostgreSQL identifier must contain 1–63 non-NUL bytes",
        ));
    }
    Ok(schema::identifier(name))
}

fn column_sql(column: &Column) -> Result<String, DatabaseError> {
    let not_null = if column.not_null { " NOT NULL" } else { "" };
    Ok(format!(
        "{} {}{not_null}",
        checked_identifier(&column.name)?,
        column.column_type.sql()
    ))
}

fn column_list(columns: &[String]) -> Result<String, DatabaseError> {
    if columns.is_empty()
        || columns.len() > 32
        || columns
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            != columns.len()
    {
        return Err(DatabaseError::invalid(
            "Expected 1–32 distinct PostgreSQL column names",
        ));
    }
    Ok(columns
        .iter()
        .map(|column| checked_identifier(column))
        .collect::<Result<Vec<_>, _>>()?
        .join(", "))
}

struct Identity {
    version: String,
    lock: Option<String>,
}

async fn identity(
    client: &impl GenericClient,
    namespace: &str,
    target: &Target<'_>,
) -> Result<Option<Identity>, DatabaseError> {
    match target {
        Target::None => Ok(None),
        Target::Schema => {
            let version: String = client
                .query_opt(
                    "SELECT oid::text FROM pg_catalog.pg_namespace WHERE nspname = $1",
                    &[&namespace],
                )
                .await
                .map_err(query_error)?
                .ok_or_else(|| DatabaseError::invalid("PostgreSQL schema is missing"))?
                .try_get(0)
                .map_err(query_error)?;
            Ok(Some(Identity {
                version,
                lock: None,
            }))
        }
        Target::Relation {
            name,
            expected_kinds,
        } => {
            let row = client.query_opt(
                "SELECT pg_catalog.md5(c.oid::text || ':' || c.xmin::text || ':' ||
                    COALESCE((SELECT string_agg(a.attnum::text || ':' || a.xmin::text, ',' ORDER BY a.attnum)
                        FROM pg_catalog.pg_attribute a WHERE a.attrelid = c.oid), '') || ':' ||
                    COALESCE((SELECT string_agg(k.oid::text || ':' || k.xmin::text, ',' ORDER BY k.oid)
                        FROM pg_catalog.pg_constraint k WHERE k.conrelid = c.oid), '')),
                    CASE WHEN c.relkind IN ('r','p','v','m') THEN c.relname
                         WHEN c.relkind IN ('i','I') THEN base.relname END
                FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
                LEFT JOIN pg_catalog.pg_index i ON i.indexrelid = c.oid
                LEFT JOIN pg_catalog.pg_class base ON base.oid = i.indrelid
                WHERE n.nspname = $1 AND c.relname = $2 AND position(c.relkind::text in $3) > 0",
                &[&namespace, name, expected_kinds],
            ).await.map_err(query_error)?.ok_or_else(|| DatabaseError::invalid("PostgreSQL DDL target is missing or changed kind"))?;
            Ok(Some(Identity {
                version: row.try_get(0).map_err(query_error)?,
                lock: row.try_get(1).map_err(query_error)?,
            }))
        }
    }
}

pub(crate) async fn plan(client: &Client, request: &DdlRequest) -> Result<DdlPlan, DatabaseError> {
    let built = request.build()?;
    let identity = identity(client, &request.namespace, &built.target).await?;
    Ok(review(built, identity))
}

fn review(built: Planned<'_>, identity: Option<Identity>) -> DdlPlan {
    let mut warnings =
        vec!["PostgreSQL takes schema locks and may block other sessions temporarily.".into()];
    if let Some(warning) = built.warning {
        warnings.push(warning.into());
    }
    if built.destructive {
        warnings.push("This operation may permanently remove data or database objects. Dependent objects are protected by RESTRICT.".into());
    }
    DdlPlan {
        sql: built.sql,
        warnings,
        destructive: built.destructive,
        target_identity: identity.map(|value| value.version),
    }
}

pub(crate) async fn apply(
    client: &mut Client,
    request: &DdlRequest,
    reviewed: &DdlPlan,
    confirmed: bool,
) -> Result<DdlPlan, DatabaseError> {
    if !confirmed {
        return Err(DatabaseError::invalid(
            "Confirm the reviewed PostgreSQL migration before applying it",
        ));
    }
    let built = request.build()?;
    let transaction = client.transaction().await.map_err(query_error)?;
    let target = identity(&transaction, &request.namespace, &built.target).await?;
    if let Some(table) = target.as_ref().and_then(|target| target.lock.as_ref()) {
        transaction
            .batch_execute(&format!(
                "LOCK TABLE {} IN ACCESS EXCLUSIVE MODE",
                schema::qualified(&request.namespace, table)?,
            ))
            .await
            .map_err(query_error)?;
    }
    let target = identity(&transaction, &request.namespace, &built.target).await?;
    let current = review(built, target);
    if current != *reviewed {
        return Err(DatabaseError::invalid(
            "PostgreSQL migration target changed after preview",
        ));
    }
    // Extended protocol accepts exactly one statement, including supplied view definitions.
    transaction
        .execute(&current.sql, &[])
        .await
        .map_err(query_error)?;
    transaction.commit().await.map_err(|error| {
        let mapped = query_error(error);
        if mapped.kind == ErrorKind::Disconnected {
            DatabaseError::new(
                mapped.kind,
                "PostgreSQL disconnected during commit; verify the migration outcome.",
            )
        } else {
            mapped
        }
    })?;
    Ok(current)
}
