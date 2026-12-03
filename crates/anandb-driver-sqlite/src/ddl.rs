//! Structured SQLite table creation with identifier-safe SQL rendering.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};

use rusqlite::{Connection, TransactionBehavior};

use serde::{Deserialize, Serialize};

use crate::browse::table::identifier;

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColumnType {
    Integer,
    Real,
    Text,
    Blob,
    Any,
    Numeric,
}

impl ColumnType {
    pub(crate) fn sql(self) -> &'static str {
        match self {
            Self::Integer => "INTEGER",
            Self::Real => "REAL",
            Self::Text => "TEXT",
            Self::Blob => "BLOB",
            Self::Any => "ANY",
            Self::Numeric => "NUMERIC",
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ColumnDefinition {
    pub name: String,
    pub column_type: ColumnType,
    pub not_null: bool,
    pub unique: bool,
    #[serde(default)]
    pub default: Option<ColumnDefault>,
    #[serde(default)]
    pub collation: Option<Collation>,
    #[serde(default)]
    pub generated: Option<GeneratedColumn>,
    #[serde(default)]
    pub check: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "camelCase",
    deny_unknown_fields
)]
pub enum ColumnDefault {
    Null,
    Integer(String),
    Real(String),
    Text(String),
    CurrentTimestamp,
    Expression(String),
}

impl ColumnDefault {
    fn sql(&self) -> Result<String, &'static str> {
        Ok(match self {
            Self::Null => "NULL".into(),
            Self::CurrentTimestamp => "CURRENT_TIMESTAMP".into(),
            Self::Expression(expression) => parenthesized_expression(expression)?,
            Self::Integer(value) => value
                .parse::<i64>()
                .map_err(|_| "Default INTEGER must be in int64 range")?
                .to_string(),
            Self::Real(value) => {
                let number = value
                    .parse::<f64>()
                    .map_err(|_| "Default REAL must be a finite number")?;
                if !number.is_finite() {
                    return Err("Default REAL must be a finite number");
                }
                // Scientific notation ensures integral real defaults retain their REAL type.
                format!("{number:e}")
            }
            Self::Text(value) => {
                if value.contains('\0') || value.len() > 4096 {
                    return Err("Default TEXT must be at most 4 KiB and cannot contain NUL");
                }
                format!("'{}'", value.replace('\'', "''"))
            }
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Collation {
    Binary,
    Nocase,
    Rtrim,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GeneratedColumn {
    pub expression: String,
    pub stored: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReferentialAction {
    NoAction,
    Restrict,
    Cascade,
    SetNull,
    SetDefault,
}

impl ReferentialAction {
    fn sql(&self) -> &'static str {
        match self {
            Self::NoAction => "NO ACTION",
            Self::Restrict => "RESTRICT",
            Self::Cascade => "CASCADE",
            Self::SetNull => "SET NULL",
            Self::SetDefault => "SET DEFAULT",
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ForeignKeyDefinition {
    pub columns: Vec<usize>,
    pub target_table: String,
    pub target_columns: Vec<String>,
    pub on_update: ReferentialAction,
    pub on_delete: ReferentialAction,
    pub deferred: bool,
}

fn parenthesized_expression(expression: &str) -> Result<String, &'static str> {
    crate::schema_change::validate_expression(expression)?;
    Ok(format!("(\n{expression}\n)"))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CreateTable {
    pub name: String,
    pub columns: Vec<ColumnDefinition>,
    /// Zero-based column positions, in key order.
    pub primary_key: Vec<usize>,
    pub auto_increment: bool,
    pub strict: bool,
    pub without_rowid: bool,
    #[serde(default)]
    pub foreign_keys: Vec<ForeignKeyDefinition>,
    #[serde(default)]
    pub checks: Vec<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateTablePlan {
    pub sql: String,
    pub affected_object: String,
}

pub(crate) fn validate_name(name: &str) -> Result<(), &'static str> {
    if name.is_empty() || name.len() > 1024 || name.contains('\0') {
        Err("Invalid SQLite identifier")
    } else {
        Ok(())
    }
}

pub(crate) fn render_column(
    column: &ColumnDefinition,
    strict: bool,
    auto_increment: bool,
) -> Result<String, &'static str> {
    validate_name(&column.name)?;
    if strict && matches!(column.column_type, ColumnType::Numeric) {
        return Err("STRICT tables do not support the NUMERIC declaration");
    }
    let mut definition = format!("{} {}", identifier(&column.name), column.column_type.sql());
    if auto_increment {
        definition.push_str(" PRIMARY KEY AUTOINCREMENT");
    }
    if column.not_null {
        definition.push_str(" NOT NULL");
    }
    if column.unique {
        definition.push_str(" UNIQUE");
    }
    if let Some(collation) = &column.collation {
        definition.push_str(match collation {
            Collation::Binary => " COLLATE BINARY",
            Collation::Nocase => " COLLATE NOCASE",
            Collation::Rtrim => " COLLATE RTRIM",
        });
    }
    if let Some(generated) = &column.generated {
        if column.default.is_some() || auto_increment {
            return Err("A generated column cannot have a default or AUTOINCREMENT");
        }
        definition.push_str(" GENERATED ALWAYS AS ");
        definition.push_str(&parenthesized_expression(&generated.expression)?);
        definition.push_str(if generated.stored {
            " STORED"
        } else {
            " VIRTUAL"
        });
    }
    if let Some(check) = &column.check {
        definition.push_str(" CHECK ");
        definition.push_str(&parenthesized_expression(check)?);
    }
    if let Some(default) = &column.default {
        definition.push_str(" DEFAULT ");
        definition.push_str(&default.sql()?);
    }
    Ok(definition)
}

impl CreateTable {
    pub fn plan(&self) -> Result<CreateTablePlan, &'static str> {
        validate_name(&self.name)?;
        if self.name.to_ascii_lowercase().starts_with("sqlite_") {
            return Err("Table names beginning with sqlite_ are reserved");
        }
        if !(1..=256).contains(&self.columns.len()) || self.primary_key.len() > self.columns.len() {
            return Err("Table requires 1–256 columns and a valid primary key");
        }
        if self.without_rowid && self.primary_key.is_empty() {
            return Err("WITHOUT ROWID requires a primary key");
        }
        let mut key_positions = HashSet::new();
        for &position in &self.primary_key {
            if position >= self.columns.len() || !key_positions.insert(position) {
                return Err("Primary key positions must be distinct existing columns");
            }
        }
        if self.auto_increment
            && (self.without_rowid
                || self.primary_key.len() != 1
                || !matches!(
                    self.columns[self.primary_key[0]].column_type,
                    ColumnType::Integer
                ))
        {
            return Err("AUTOINCREMENT requires one INTEGER PRIMARY KEY on a rowid table");
        }

        let mut names = HashSet::new();
        let mut definitions = Vec::with_capacity(self.columns.len() + 1);
        for (position, column) in self.columns.iter().enumerate() {
            validate_name(&column.name)?;
            if !names.insert(column.name.to_ascii_lowercase()) {
                return Err("Column names must be distinct under SQLite identifier comparison");
            }
            definitions.push(render_column(
                column,
                self.strict,
                self.auto_increment && self.primary_key == [position],
            )?);
        }
        if !self.primary_key.is_empty() && !self.auto_increment {
            let key = self
                .primary_key
                .iter()
                .map(|&position| identifier(&self.columns[position].name))
                .collect::<Vec<_>>();
            definitions.push(format!("PRIMARY KEY ({})", key.join(", ")));
        }

        if self.foreign_keys.len() > 256 || self.checks.len() > 256 {
            return Err(
                "A table supports at most 256 foreign keys and 256 table CHECK constraints in the designer",
            );
        }
        for key in &self.foreign_keys {
            validate_name(&key.target_table)?;
            let mut local = HashSet::new();
            if key.columns.is_empty()
                || key
                    .columns
                    .iter()
                    .any(|&column| column >= self.columns.len() || !local.insert(column))
            {
                return Err("Foreign key positions must identify distinct existing columns");
            }
            if !key.target_columns.is_empty() && key.target_columns.len() != key.columns.len() {
                return Err("Referenced and local foreign key columns must have the same count");
            }
            let referenced = key
                .target_columns
                .iter()
                .map(|name| {
                    validate_name(name)?;
                    Ok(identifier(name))
                })
                .collect::<Result<Vec<_>, &str>>()?;
            let reference_columns = if referenced.is_empty() {
                String::new()
            } else {
                format!(" ({})", referenced.join(", "))
            };
            let columns = key
                .columns
                .iter()
                .map(|&position| identifier(&self.columns[position].name))
                .collect::<Vec<_>>();
            definitions.push(format!(
                "FOREIGN KEY ({}) REFERENCES {}{reference_columns} ON UPDATE {} ON DELETE {}{}",
                columns.join(", "),
                identifier(&key.target_table),
                key.on_update.sql(),
                key.on_delete.sql(),
                if key.deferred {
                    " DEFERRABLE INITIALLY DEFERRED"
                } else {
                    ""
                }
            ));
        }
        for check in &self.checks {
            definitions.push(format!("CHECK {}", parenthesized_expression(check)?));
        }

        let options = match (self.strict, self.without_rowid) {
            (true, true) => " STRICT, WITHOUT ROWID",
            (true, false) => " STRICT",
            (false, true) => " WITHOUT ROWID",
            (false, false) => "",
        };
        let sql = format!(
            "CREATE TABLE main.{} (\n    {}\n){options};",
            identifier(&self.name),
            definitions.join(",\n    ")
        );
        if sql.len() > crate::schema::MAX_METADATA_TEXT_BYTES {
            return Err("Table definition exceeds the 64 KiB schema metadata limit");
        }
        Ok(CreateTablePlan {
            sql,
            affected_object: self.name.clone(),
        })
    }
}

impl CreateTablePlan {
    pub(crate) fn apply(
        self,
        connection: &mut Connection,
        expected_version: i64,
        closed: &AtomicBool,
    ) -> Result<Self, String> {
        if !connection.is_autocommit() {
            return Err("Finish the SQL editor transaction before creating a table".into());
        }
        let sqlite_error = |error: rusqlite::Error| error.to_string();
        let journal: String = connection
            .query_row("PRAGMA main.journal_mode", [], |row| row.get(0))
            .map_err(sqlite_error)?;
        let synchronous: i64 = connection
            .query_row("PRAGMA main.synchronous", [], |row| row.get(0))
            .map_err(sqlite_error)?;
        if journal == "off" || journal == "memory" || synchronous == 0 {
            return Err(
                "Table creation requires WAL or an on-disk journal with synchronous enabled".into(),
            );
        }
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(sqlite_error)?;
        if crate::browse::table::schema_version(&transaction).map_err(sqlite_error)?
            != expected_version
        {
            return Err(
                "SQLite schema changed after preview. Refresh the schema and review again.".into(),
            );
        }
        if closed.load(Ordering::Relaxed) {
            return Err("Connection closed before table creation".into());
        }
        transaction.execute(&self.sql, []).map_err(sqlite_error)?;
        // Preparing this check also detects mismatched referenced keys in an empty table.
        let mut check = transaction
            .prepare("SELECT 1 FROM pragma_foreign_key_check(?1, 'main') LIMIT 1")
            .map_err(sqlite_error)?;
        if check
            .exists([&self.affected_object])
            .map_err(sqlite_error)?
        {
            return Err("SQLite foreign key check failed for the new table".into());
        }
        drop(check);
        if closed.load(Ordering::Relaxed) {
            return Err("Connection closed before table creation committed".into());
        }
        transaction.commit().map_err(sqlite_error)?;
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::*;
    use crate::schema::read_main_schema;

    fn table() -> CreateTable {
        CreateTable {
            name: "客户\"; DROP TABLE sentinel;--".into(),
            columns: vec![
                ColumnDefinition {
                    name: "select".into(),
                    column_type: ColumnType::Integer,
                    not_null: true,
                    unique: false,
                    default: None,
                    collation: None,
                    generated: None,
                    check: None,
                },
                ColumnDefinition {
                    name: "值".into(),
                    column_type: ColumnType::Text,
                    not_null: true,
                    unique: true,
                    default: None,
                    collation: None,
                    generated: None,
                    check: None,
                },
            ],
            primary_key: vec![1, 0],
            auto_increment: false,
            strict: true,
            without_rowid: true,
            checks: Vec::new(),
            foreign_keys: Vec::new(),
        }
    }

    #[test]
    fn plan_creates_a_real_strict_table_and_preserves_identifier_and_key_order() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE sentinel(id INTEGER)")
            .unwrap();
        let plan = table().plan().unwrap();
        db.execute_batch(&plan.sql).unwrap();
        let snapshot = read_main_schema(&mut db).unwrap();
        assert!(
            snapshot
                .objects
                .iter()
                .any(|object| object.name == "sentinel")
        );
        let created = snapshot
            .objects
            .iter()
            .find(|object| object.name == plan.affected_object)
            .unwrap();
        assert_eq!(created.columns[0].primary_key_position, 2);
        assert_eq!(created.columns[1].primary_key_position, 1);
        let options = created.table_options.as_ref().unwrap();
        assert!(options.strict && options.without_rowid);
    }

    #[test]
    fn creation_checks_schema_version_inside_the_write_transaction() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let mut db = Connection::open(file.path()).unwrap();
        let other = Connection::open(file.path()).unwrap();
        let version = crate::browse::table::schema_version(&db).unwrap();
        other.execute("CREATE TABLE sentinel(id)", []).unwrap();
        let closed = AtomicBool::new(false);
        assert!(
            table()
                .plan()
                .unwrap()
                .apply(&mut db, version, &closed)
                .is_err()
        );
        assert!(db.is_autocommit());
        let version = crate::browse::table::schema_version(&db).unwrap();
        let created = table()
            .plan()
            .unwrap()
            .apply(&mut db, version, &closed)
            .unwrap();
        let count: i64 = other
            .query_row(
                "SELECT count(*) FROM main.sqlite_schema WHERE type = 'table' AND name = ?1",
                [&created.affected_object],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn rejects_definitions_the_schema_reader_cannot_return() {
        let mut table = table();
        table.columns = (0..64)
            .map(|i| ColumnDefinition {
                name: format!("{}-{i}", "x".repeat(1000)),
                column_type: ColumnType::Text,
                not_null: true,
                unique: true,
                default: None,
                collation: None,
                generated: None,
                check: None,
            })
            .collect();
        assert_eq!(
            table.plan(),
            Err("Table definition exceeds the 64 KiB schema metadata limit")
        );
    }

    #[test]
    fn rejects_invalid_primary_keys_and_column_declarations() {
        let mut table = table();
        table.primary_key = vec![0, 0];
        assert!(table.plan().is_err());
        table.primary_key = vec![0];
        table.auto_increment = true;
        assert!(table.plan().is_err());
        table.without_rowid = false;
        assert!(
            table
                .plan()
                .unwrap()
                .sql
                .contains("PRIMARY KEY AUTOINCREMENT")
        );
        table.columns[1].column_type = ColumnType::Numeric;
        assert!(table.plan().is_err());
    }
}
