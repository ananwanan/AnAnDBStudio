use std::collections::HashSet;

use anandb_core::{DatabaseError, Dialect, MAX_SQL_BYTES, SchemaObjectKind};
use serde::{Deserialize, Serialize};

use crate::schema::{identifier, qualified};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DdlRequest {
    pub namespace: String,
    pub name: String,
    pub expected_definition: Option<String>,
    pub change: DdlChange,
}

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum DdlChange {
    CreateDatabase {
        charset: Option<String>,
        collation: Option<String>,
    },
    CreateTable {
        columns: Vec<ColumnDefinition>,
        primary_key: Vec<String>,
        engine: StorageEngine,
        charset: Option<String>,
        collation: Option<String>,
    },
    RenameTable {
        new_name: String,
    },
    DropTable,
    AddColumn {
        column: ColumnDefinition,
    },
    RenameColumn {
        column: String,
        new_name: String,
    },
    DropColumn {
        column: String,
    },
    CreateIndex {
        index_name: String,
        unique: bool,
        columns: Vec<IndexColumn>,
    },
    DropIndex {
        index_name: String,
    },
    AddForeignKey {
        constraint_name: String,
        columns: Vec<String>,
        referenced_namespace: String,
        referenced_table: String,
        referenced_columns: Vec<String>,
        on_delete: ReferentialAction,
    },
    DropForeignKey {
        constraint_name: String,
    },
    CreateView {
        select_sql: String,
    },
    ReplaceView {
        select_sql: String,
    },
    DropView,
    CreateTrigger {
        trigger_name: String,
        event: TriggerEvent,
        column: String,
        value: TriggerValue,
    },
    DropTrigger,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ColumnDefinition {
    pub name: String,
    pub data_type: ColumnType,
    pub nullable: bool,
    pub auto_increment: bool,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum ColumnType {
    Boolean,
    Integer { unsigned: bool },
    BigInt { unsigned: bool },
    Decimal { precision: u8, scale: u8 },
    Varchar { length: u16 },
    Varbinary { length: u16 },
    Text,
    Blob,
    Date,
    DateTime,
    Timestamp,
    Json,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StorageEngine {
    InnoDb,
    MyIsam,
    Memory,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct IndexColumn {
    pub name: String,
    pub descending: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReferentialAction {
    Restrict,
    Cascade,
    SetNull,
    NoAction,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TriggerEvent {
    BeforeInsert,
    BeforeUpdate,
}

#[derive(Deserialize)]
#[serde(
    tag = "type",
    content = "value",
    rename_all = "camelCase",
    deny_unknown_fields
)]
pub enum TriggerValue {
    Null,
    Integer(String),
    Text(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DdlRisk {
    DefinitionChange,
    TableRewrite,
    DataLoss,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DdlPlan {
    pub sql: String,
    pub implicitly_commits: bool,
    pub risk: DdlRisk,
    pub affected_object: String,
    pub recovery: &'static str,
    #[serde(skip)]
    pub(crate) expected_kind: Option<SchemaObjectKind>,
    #[serde(skip)]
    pub(crate) prepare_required: bool,
}

impl DdlRequest {
    pub(crate) fn plan(
        &self,
        dialect: Dialect,
        version: (u16, u16, u16),
    ) -> Result<DdlPlan, DatabaseError> {
        let target = if matches!(self.change, DdlChange::CreateDatabase { .. }) {
            identifier(&self.name)?
        } else {
            qualified(&self.namespace, &self.name)?
        };
        let alter = |suffix| format!("ALTER TABLE {target} {suffix}");
        let (sql, risk, expected_kind) = match &self.change {
            DdlChange::CreateDatabase { charset, collation } => {
                let name = identifier(&self.name)?;
                let options = charset_options(charset, collation)?;
                (
                    format!("CREATE DATABASE {name}{options}"),
                    DdlRisk::DefinitionChange,
                    None,
                )
            }
            DdlChange::CreateTable {
                columns,
                primary_key,
                engine,
                charset,
                collation,
            } => {
                if columns.is_empty() || columns.len() > 256 {
                    return Err(DatabaseError::invalid(
                        "A MySQL table draft requires 1–256 columns",
                    ));
                }
                let mut names = HashSet::new();
                let mut rendered = Vec::new();
                for column in columns {
                    if !names.insert(column.name.to_ascii_lowercase()) {
                        return Err(DatabaseError::invalid(
                            "MySQL table draft column names must be unique",
                        ));
                    }
                    if column.auto_increment && primary_key.first() != Some(&column.name) {
                        return Err(DatabaseError::invalid(
                            "AUTO_INCREMENT must be the first primary key column",
                        ));
                    }
                    rendered.push(render_column(column, dialect, version)?);
                }
                if !primary_key.is_empty() {
                    if primary_key
                        .iter()
                        .any(|name| !names.contains(&name.to_ascii_lowercase()))
                    {
                        return Err(DatabaseError::invalid(
                            "Primary key columns must belong to the table",
                        ));
                    }
                    rendered.push(format!("PRIMARY KEY ({})", identifiers(primary_key)?));
                }
                let selected_engine = match engine {
                    StorageEngine::InnoDb => "InnoDB",
                    StorageEngine::MyIsam => "MyISAM",
                    StorageEngine::Memory => "MEMORY",
                };
                let options = charset_options(charset, collation)?;
                let columns = rendered.join(",\n  ");
                (
                    format!(
                        "CREATE TABLE {target} (\n  {columns}\n) ENGINE={selected_engine}{options}"
                    ),
                    DdlRisk::DefinitionChange,
                    None,
                )
            }
            DdlChange::RenameTable { new_name } => {
                let next = qualified(&self.namespace, new_name)?;
                (
                    format!("RENAME TABLE {target} TO {next}"),
                    DdlRisk::DefinitionChange,
                    Some(SchemaObjectKind::Table),
                )
            }
            DdlChange::DropTable => (
                format!("DROP TABLE {target}"),
                DdlRisk::DataLoss,
                Some(SchemaObjectKind::Table),
            ),
            DdlChange::AddColumn { column } => (
                alter(format!(
                    "ADD COLUMN {}",
                    render_column(column, dialect, version)?
                )),
                DdlRisk::TableRewrite,
                Some(SchemaObjectKind::Table),
            ),
            DdlChange::RenameColumn { column, new_name } => {
                if (dialect == Dialect::MySql && version < (8, 0, 0))
                    || (dialect == Dialect::MariaDb && version < (10, 5, 2))
                {
                    return Err(DatabaseError::invalid(
                        "This server version does not support RENAME COLUMN",
                    ));
                }
                (
                    alter(format!(
                        "RENAME COLUMN {} TO {}",
                        identifier(column)?,
                        identifier(new_name)?
                    )),
                    DdlRisk::DefinitionChange,
                    Some(SchemaObjectKind::Table),
                )
            }
            DdlChange::DropColumn { column } => (
                alter(format!("DROP COLUMN {}", identifier(column)?)),
                DdlRisk::DataLoss,
                Some(SchemaObjectKind::Table),
            ),
            DdlChange::CreateIndex {
                index_name,
                unique,
                columns,
            } => {
                if columns.is_empty() || columns.len() > 16 {
                    return Err(DatabaseError::invalid(
                        "MySQL index requires 1–16 indexed columns",
                    ));
                }
                let mut terms = Vec::new();
                for column in columns {
                    if column.descending
                        && ((dialect == Dialect::MySql && version < (8, 0, 0))
                            || (dialect == Dialect::MariaDb && version < (10, 8, 0)))
                    {
                        return Err(DatabaseError::invalid(
                            "This server cannot persist descending index terms",
                        ));
                    }
                    let direction = if column.descending { "DESC" } else { "ASC" };
                    terms.push(format!("{} {direction}", identifier(&column.name)?));
                }
                let modifier = if *unique { "UNIQUE " } else { "" };
                let name = identifier(index_name)?;
                let terms = terms.join(", ");
                (
                    format!("CREATE {modifier}INDEX {name} ON {target} ({terms})"),
                    DdlRisk::TableRewrite,
                    Some(SchemaObjectKind::Table),
                )
            }
            DdlChange::DropIndex { index_name } => (
                format!("DROP INDEX {} ON {target}", identifier(index_name)?),
                DdlRisk::DefinitionChange,
                Some(SchemaObjectKind::Table),
            ),
            DdlChange::AddForeignKey {
                constraint_name,
                columns,
                referenced_namespace,
                referenced_table,
                referenced_columns,
                on_delete,
            } => {
                if columns.len() != referenced_columns.len() {
                    return Err(DatabaseError::invalid(
                        "Foreign key column groups must have equal sizes",
                    ));
                }
                let action = match on_delete {
                    ReferentialAction::Restrict => "RESTRICT",
                    ReferentialAction::Cascade => "CASCADE",
                    ReferentialAction::SetNull => "SET NULL",
                    ReferentialAction::NoAction => "NO ACTION",
                };
                (
                    alter(format!(
                        "ADD CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({}) ON DELETE {action}",
                        identifier(constraint_name)?,
                        identifiers(columns)?,
                        qualified(referenced_namespace, referenced_table)?,
                        identifiers(referenced_columns)?,
                    )),
                    DdlRisk::TableRewrite,
                    Some(SchemaObjectKind::Table),
                )
            }
            DdlChange::DropForeignKey { constraint_name } => (
                alter(format!("DROP FOREIGN KEY {}", identifier(constraint_name)?)),
                DdlRisk::DefinitionChange,
                Some(SchemaObjectKind::Table),
            ),
            DdlChange::CreateView { select_sql } => {
                validate_view_query(select_sql)?;
                (
                    format!("CREATE SQL SECURITY INVOKER VIEW {target} AS {select_sql}"),
                    DdlRisk::DefinitionChange,
                    None,
                )
            }
            DdlChange::ReplaceView { select_sql } => {
                validate_view_query(select_sql)?;
                let (algorithm, security, check) =
                    view_options(self.expected_definition.as_deref())?;
                (
                    format!(
                        "CREATE OR REPLACE ALGORITHM={algorithm} DEFINER=CURRENT_USER SQL SECURITY {security} VIEW {target} AS {select_sql}{check}"
                    ),
                    DdlRisk::DefinitionChange,
                    Some(SchemaObjectKind::View),
                )
            }
            DdlChange::DropView => (
                format!("DROP VIEW {target}"),
                DdlRisk::DefinitionChange,
                Some(SchemaObjectKind::View),
            ),
            DdlChange::CreateTrigger {
                trigger_name,
                event,
                column,
                value,
            } => {
                let trigger = qualified(&self.namespace, trigger_name)?;
                let column = identifier(column)?;
                let event = match event {
                    TriggerEvent::BeforeInsert => "BEFORE INSERT",
                    TriggerEvent::BeforeUpdate => "BEFORE UPDATE",
                };
                let value = render_trigger_value(value)?;
                (
                    format!(
                        "CREATE TRIGGER {trigger} {event} ON {target} FOR EACH ROW SET NEW.{column} = {value}"
                    ),
                    DdlRisk::DefinitionChange,
                    Some(SchemaObjectKind::Table),
                )
            }
            DdlChange::DropTrigger => (
                format!("DROP TRIGGER {target}"),
                DdlRisk::DefinitionChange,
                Some(SchemaObjectKind::Trigger),
            ),
        };
        if sql.len() > MAX_SQL_BYTES
            || self
                .expected_definition
                .as_ref()
                .is_some_and(|definition| definition.len() > MAX_SQL_BYTES)
        {
            return Err(DatabaseError::limit(
                "MySQL DDL exceeds the allowed definition size",
            ));
        }
        Ok(DdlPlan {
            sql,
            implicitly_commits: true,
            risk,
            affected_object: target,
            recovery: "Run one statement on a separate session. Review the current definition after interruption and use a verified backup for data recovery.",
            expected_kind,
            prepare_required: matches!(
                self.change,
                DdlChange::CreateView { .. } | DdlChange::ReplaceView { .. }
            ),
        })
    }
}

fn validate_view_query(query: &str) -> Result<(), DatabaseError> {
    let first = query.split_whitespace().next();
    if query.contains('\0')
        || !first.is_some_and(|word| {
            word.eq_ignore_ascii_case("SELECT") || word.eq_ignore_ascii_case("WITH")
        })
    {
        return Err(DatabaseError::invalid(
            "A view query must begin with SELECT or WITH",
        ));
    }
    Ok(())
}

fn view_options(
    definition: Option<&str>,
) -> Result<(&'static str, &'static str, &'static str), DatabaseError> {
    let invalid = || DatabaseError::invalid("The reviewed view definition could not be preserved");
    let source = definition.ok_or_else(invalid)?.trim_end();
    let prefix = source
        .strip_prefix("CREATE ALGORITHM=")
        .ok_or_else(invalid)?;
    let (algorithm, options) = prefix.split_once(" DEFINER=").ok_or_else(invalid)?;
    let algorithm = match algorithm {
        "MERGE" => "MERGE",
        "TEMPTABLE" => "TEMPTABLE",
        "UNDEFINED" => "UNDEFINED",
        _ => return Err(invalid()),
    };
    // The server quotes decoded identifiers. Scan both account atoms before reading keywords.
    let options = after_quoted_identifier(options)
        .and_then(|tail| tail.strip_prefix('@'))
        .and_then(after_quoted_identifier)
        .ok_or_else(invalid)?;
    let security = if options.starts_with(" SQL SECURITY INVOKER VIEW ") {
        "INVOKER"
    } else if options.starts_with(" SQL SECURITY DEFINER VIEW ") {
        "DEFINER"
    } else {
        return Err(invalid());
    };
    let upper = source.to_ascii_uppercase();
    let check = if upper.ends_with(" WITH LOCAL CHECK OPTION") {
        " WITH LOCAL CHECK OPTION"
    } else if upper.ends_with(" WITH CASCADED CHECK OPTION")
        || upper.ends_with(" WITH CHECK OPTION")
    {
        " WITH CASCADED CHECK OPTION"
    } else {
        ""
    };
    Ok((algorithm, security, check))
}

fn after_quoted_identifier(input: &str) -> Option<&str> {
    let tail = input.strip_prefix('`')?;
    let mut bytes = tail.bytes().enumerate().peekable();
    while let Some((index, byte)) = bytes.next() {
        if byte == b'`' {
            if bytes.peek().is_some_and(|(_, byte)| *byte == b'`') {
                bytes.next();
            } else {
                return Some(&tail[index + 1..]);
            }
        }
    }
    None
}

fn render_trigger_value(value: &TriggerValue) -> Result<String, DatabaseError> {
    match value {
        TriggerValue::Null => Ok("NULL".into()),
        TriggerValue::Integer(value) => value
            .parse::<i64>()
            .map(|value| value.to_string())
            .map_err(|_| DatabaseError::invalid("Trigger integer must be a signed 64-bit value")),
        TriggerValue::Text(value) if value.len() <= anandb_core::MAX_CELL_BYTES => {
            // Hexadecimal text literals do not depend on the session's backslash mode.
            let hex = crate::values::hex(value.as_bytes());
            Ok(format!("CONVERT(X'{hex}' USING utf8mb4)"))
        }
        TriggerValue::Text(_) => Err(DatabaseError::limit("Trigger text exceeds 64 KiB")),
    }
}

fn identifiers(names: &[String]) -> Result<String, DatabaseError> {
    if names.is_empty() || names.len() > 16 {
        return Err(DatabaseError::invalid(
            "A MySQL key requires between 1 and 16 columns",
        ));
    }
    let mut seen = HashSet::new();
    names
        .iter()
        .map(|name| {
            if !seen.insert(name.to_ascii_lowercase()) {
                return Err(DatabaseError::invalid("A key cannot repeat a column"));
            }
            identifier(name)
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|values| values.join(", "))
}

fn charset_options(
    charset: &Option<String>,
    collation: &Option<String>,
) -> Result<String, DatabaseError> {
    let mut options = String::new();
    if let Some(value) = charset {
        options.push_str(&format!(" DEFAULT CHARACTER SET {}", identifier(value)?));
    }
    if let Some(value) = collation {
        options.push_str(&format!(" COLLATE {}", identifier(value)?));
    }
    Ok(options)
}

fn render_column(
    column: &ColumnDefinition,
    dialect: Dialect,
    version: (u16, u16, u16),
) -> Result<String, DatabaseError> {
    let invalid =
        || DatabaseError::invalid("Column type or size is not supported by this MySQL server");
    let data_type = match column.data_type {
        ColumnType::Boolean => "BOOLEAN".into(),
        ColumnType::Integer { unsigned: false } => "INT".into(),
        ColumnType::Integer { unsigned: true } => "INT UNSIGNED".into(),
        ColumnType::BigInt { unsigned: false } => "BIGINT".into(),
        ColumnType::BigInt { unsigned: true } => "BIGINT UNSIGNED".into(),
        ColumnType::Decimal { precision, scale } => {
            let scale_max = if dialect == Dialect::MariaDb && version >= (10, 2, 1) {
                38
            } else {
                30
            };
            if precision == 0 || precision > 65 || scale > precision || scale > scale_max {
                return Err(invalid());
            }
            format!("DECIMAL({precision},{scale})")
        }
        ColumnType::Varchar { length } if length > 0 => format!("VARCHAR({length})"),
        ColumnType::Varbinary { length } if length > 0 => format!("VARBINARY({length})"),
        ColumnType::Text => "TEXT".into(),
        ColumnType::Blob => "BLOB".into(),
        ColumnType::Date => "DATE".into(),
        ColumnType::DateTime => "DATETIME(6)".into(),
        ColumnType::Timestamp => "TIMESTAMP(6)".into(),
        ColumnType::Json
            if (dialect == Dialect::MySql && version >= (5, 7, 8))
                || (dialect == Dialect::MariaDb && version >= (10, 2, 7)) =>
        {
            "JSON".into()
        }
        _ => return Err(invalid()),
    };
    if column.auto_increment
        && (column.nullable
            || !matches!(
                column.data_type,
                ColumnType::Integer { .. } | ColumnType::BigInt { .. }
            ))
    {
        return Err(DatabaseError::invalid(
            "AUTO_INCREMENT requires a non-null integer field",
        ));
    }
    let null_mode = if column.nullable {
        " NULL"
    } else {
        " NOT NULL"
    };
    let increment = if column.auto_increment {
        " AUTO_INCREMENT"
    } else {
        ""
    };
    Ok(format!(
        "{} {data_type}{null_mode}{increment}",
        identifier(&column.name)?
    ))
}
