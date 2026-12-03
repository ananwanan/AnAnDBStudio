use std::collections::BTreeMap;

use anandb_core::{DatabaseError, DatabaseValue, MAX_CELL_BYTES, MAX_SQL_BYTES, SchemaObjectKind};
use mysql_async::{Conn, Params, Row, TxOpts, Value, prelude::*};
use serde::{Deserialize, Serialize};

use crate::{OperationError, schema, schema::ColumnMetadata, values};

pub const MAX_EDIT_BYTES: usize = 1024 * 1024;
const MAX_EDITS: usize = 64;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EditRequest {
    pub namespace: String,
    pub table: String,
    pub expected_definition: String,
    pub changes: Vec<RowChange>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum RowChange {
    Insert {
        values: BTreeMap<String, DatabaseValue>,
    },
    Update {
        original: Vec<DatabaseValue>,
        values: BTreeMap<String, DatabaseValue>,
    },
    Delete {
        original: Vec<DatabaseValue>,
    },
}

#[derive(Default, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditSummary {
    pub inserted: u32,
    pub updated: u32,
    pub deleted: u32,
}

impl EditRequest {
    pub(crate) fn validate(&self) -> Result<(), DatabaseError> {
        if self.changes.is_empty()
            || self.changes.len() > MAX_EDITS
            || self.expected_definition.is_empty()
            || self.expected_definition.len() > MAX_SQL_BYTES
        {
            return Err(DatabaseError::invalid(
                "MySQL edit needs a schema definition and 1–64 row changes",
            ));
        }
        let mut bytes = self.expected_definition.len();
        for change in &self.changes {
            let (original, updates) = match change {
                RowChange::Insert { values } => (&[][..], Some(values)),
                RowChange::Update { original, values } => (&original[..], Some(values)),
                RowChange::Delete { original } => (&original[..], None),
            };
            bytes += updates
                .iter()
                .flat_map(|map| map.keys())
                .map(String::len)
                .sum::<usize>();
            for value in original
                .iter()
                .chain(updates.into_iter().flatten().map(|(_, value)| value))
            {
                bytes += match value {
                    DatabaseValue::Null | DatabaseValue::Boolean(_) => 32,
                    DatabaseValue::Integer(s)
                    | DatabaseValue::UnsignedInteger(s)
                    | DatabaseValue::Decimal(s)
                    | DatabaseValue::Real(s)
                    | DatabaseValue::Text(s)
                    | DatabaseValue::Binary(s)
                    | DatabaseValue::EngineText(s)
                    | DatabaseValue::Opaque(s) => 32 + s.len(),
                };
                if bytes > MAX_EDIT_BYTES {
                    return Err(DatabaseError::limit("MySQL edit batch exceeds 1 MiB"));
                }
            }
        }
        Ok(())
    }
}

pub(crate) async fn apply(
    connection: &mut Conn,
    request: EditRequest,
) -> Result<EditSummary, OperationError> {
    connection
        .query_drop("SET SESSION sql_mode = 'STRICT_ALL_TABLES,NO_ENGINE_SUBSTITUTION'")
        .await?;
    connection
        .query_drop("SET SESSION time_zone = '+00:00'")
        .await?;
    let target = schema::qualified(&request.namespace, &request.table)?;
    let mut transaction = connection.start_transaction(TxOpts::default()).await?;
    let result = async {
        // The read holds the table metadata lock through commit or rollback.
        transaction.query_drop(format!("SELECT * FROM {target} LIMIT 0")).await?;
        let (table, columns) = schema::table(&mut transaction, &request.namespace, &request.table).await?;
        if table.is_view || table.engine.as_deref() != Some("InnoDB") {
            return Err(DatabaseError::invalid("Grid changes require an InnoDB table").into());
        }
        let definition = schema::definition(
            &mut transaction, &request.namespace, SchemaObjectKind::Table, &request.table,
        ).await?;
        if definition.as_deref() != Some(&request.expected_definition) {
            return Err(DatabaseError::invalid("The table definition changed since review").into());
        }
        // Trigger metadata is filtered by privileges. Check that an empty result can be trusted.
        let identity: Option<String> = transaction.query_first("SELECT CURRENT_USER()").await?;
        let (user, host) = identity.as_deref().and_then(|value| value.rsplit_once('@'))
            .ok_or_else(|| DatabaseError::invalid("Cannot verify MySQL trigger visibility"))?;
        let grantee = format!("'{}'@'{}'", user.replace('\'', "''"), host.replace('\'', "''"));
        let visible = transaction.exec_first::<u64, _, _>(
            "SELECT COUNT(*) FROM (
                SELECT GRANTEE FROM information_schema.USER_PRIVILEGES WHERE PRIVILEGE_TYPE = 'TRIGGER' AND GRANTEE = ?
                UNION ALL
                SELECT GRANTEE FROM information_schema.SCHEMA_PRIVILEGES WHERE PRIVILEGE_TYPE = 'TRIGGER' AND GRANTEE = ? AND BINARY TABLE_SCHEMA = ?
                UNION ALL
                SELECT GRANTEE FROM information_schema.TABLE_PRIVILEGES WHERE PRIVILEGE_TYPE = 'TRIGGER' AND GRANTEE = ? AND BINARY TABLE_SCHEMA = ? AND BINARY TABLE_NAME = ?
            ) grants",
            (&grantee, &grantee, &request.namespace, &grantee, &request.namespace, &request.table),
        ).await?;
        if !visible.is_some_and(|count| count > 0) {
            return Err(DatabaseError::invalid("Grid writes require direct TRIGGER privilege so trigger visibility can be verified").into());
        }
        let triggers = transaction.exec_first::<u64, _, _>(
            "SELECT COUNT(*) FROM information_schema.TRIGGERS WHERE BINARY EVENT_OBJECT_SCHEMA = ? AND BINARY EVENT_OBJECT_TABLE = ?",
            (&request.namespace, &request.table),
        ).await?;
        if triggers != Some(0) {
            return Err(DatabaseError::invalid("Grid writes require a table without triggers").into());
        }

        let mut keys: Vec<_> = columns.iter().enumerate().filter_map(|(index, column)| {
            column.primary_key_position.map(|position| (position, index))
        }).collect();
        keys.sort_unstable();
        if keys.is_empty() || keys.iter().any(|(_, index)| columns[*index].nullable) {
            return Err(DatabaseError::invalid("Grid changes require a non-null primary key").into());
        }
        let key_names: Vec<_> = keys.iter().map(|(_, index)| schema::identifier(&columns[*index].name))
            .collect::<Result<_, _>>()?;
        let predicate = key_names.iter().map(|key| format!("{key} = ?")).collect::<Vec<_>>().join(" AND ");
        let mut summary = EditSummary::default();
        for change in request.changes {
            match change {
                RowChange::Insert { values } => {
                    let assignments = assignments(&values, &columns)?;
                    let names = assignments.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>().join(", ");
                    let placeholders = vec!["?"; assignments.len()].join(", ");
                    let sql = format!("INSERT INTO {target} ({names}) VALUES ({placeholders})");
                    one_row(&mut transaction, sql, assignments.into_iter().map(|(_, value)| value).collect()).await?;
                    summary.inserted += 1;
                }
                RowChange::Update { original, values } => {
                    if values.is_empty() {
                        return Err(DatabaseError::invalid("No fields were specified for update").into());
                    }
                    let key_values = lock_original(&mut transaction, &target, &predicate, &columns, &keys, &original).await?;
                    let assignments = assignments(&values, &columns)?;
                    let fields = assignments.iter().map(|(name, _)| format!("{name} = ?")).collect::<Vec<_>>().join(", ");
                    let params = assignments.into_iter().map(|(_, value)| value).chain(key_values).collect();
                    one_row(&mut transaction, format!("UPDATE {target} SET {fields} WHERE {predicate}"), params).await?;
                    summary.updated += 1;
                }
                RowChange::Delete { original } => {
                    let key_values = lock_original(&mut transaction, &target, &predicate, &columns, &keys, &original).await?;
                    one_row(&mut transaction, format!("DELETE FROM {target} WHERE {predicate}"), key_values).await?;
                    summary.deleted += 1;
                }
            }
        }
        Ok(summary)
    }.await;

    match result {
        Ok(summary) => {
            transaction.commit().await?;
            Ok(summary)
        }
        Err(error) => {
            transaction.rollback().await?;
            Err(error)
        }
    }
}

fn assignments(
    values: &BTreeMap<String, DatabaseValue>,
    columns: &[ColumnMetadata],
) -> Result<Vec<(String, Value)>, DatabaseError> {
    values
        .iter()
        .map(|(name, value)| {
            let column = columns
                .iter()
                .find(|column| column.name == *name)
                .ok_or_else(|| DatabaseError::invalid("The edited column no longer exists"))?;
            let metadata = column.extra.to_ascii_uppercase();
            if metadata.contains("VIRTUAL GENERATED") || metadata.contains("STORED GENERATED") {
                return Err(DatabaseError::invalid(
                    "Generated MySQL columns are read only",
                ));
            }
            Ok((schema::identifier(name)?, bind(value, column)?))
        })
        .collect()
}

async fn lock_original(
    connection: &mut impl Queryable,
    target: &str,
    predicate: &str,
    columns: &[ColumnMetadata],
    keys: &[(u16, usize)],
    original: &[DatabaseValue],
) -> Result<Vec<Value>, OperationError> {
    if original.len() != columns.len() {
        return Err(DatabaseError::invalid("MySQL row snapshot is incomplete").into());
    }
    let parameters = keys
        .iter()
        .map(|(_, index)| {
            if original[*index] == DatabaseValue::Null {
                return Err(DatabaseError::invalid(
                    "MySQL row snapshot is missing a key value",
                ));
            }
            bind(&original[*index], &columns[*index])
        })
        .collect::<Result<Vec<_>, _>>()?;
    let fields = columns
        .iter()
        .map(|column| schema::identifier(&column.name))
        .collect::<Result<Vec<_>, _>>()?
        .join(", ");
    let sql = format!("SELECT {fields} FROM {target} WHERE {predicate} LIMIT 2 FOR UPDATE");
    let mut result = connection
        .exec_iter(sql, Params::Positional(parameters.clone()))
        .await?;
    let result_columns = result.columns().unwrap_or_default();
    let first = result.next().await?;
    let extra = result.next().await?.is_some();
    result.drop_result().await?;
    if extra
        || first
            .map(|row: Row| values::decode_row(row, &result_columns))
            .transpose()?
            .as_deref()
            != Some(original)
    {
        return Err(DatabaseError::invalid("The row changed or was deleted on the server").into());
    }
    Ok(parameters)
}

async fn one_row(
    connection: &mut impl Queryable,
    sql: String,
    parameters: Vec<Value>,
) -> Result<(), OperationError> {
    let result = connection
        .exec_iter(sql, Params::Positional(parameters))
        .await?;
    let affected = result.affected_rows();
    result.drop_result().await?;
    if affected != 1 {
        return Err(DatabaseError::invalid("MySQL expected exactly one affected row").into());
    }
    Ok(())
}

fn bind(value: &DatabaseValue, column: &ColumnMetadata) -> Result<Value, DatabaseError> {
    let invalid = || DatabaseError::invalid("The value does not match the MySQL column type");
    let kind = column
        .type_name
        .split([' ', '('])
        .next()
        .unwrap_or_default();
    let value = match value {
        DatabaseValue::Null if column.nullable => Value::NULL,
        DatabaseValue::Boolean(value) if column.type_name.starts_with("tinyint(1)") => {
            Value::Int(i64::from(*value))
        }
        DatabaseValue::Integer(value) if is_integral(kind) => {
            Value::Int(value.parse().map_err(|_| invalid())?)
        }
        DatabaseValue::UnsignedInteger(value) if is_integral(kind) => {
            Value::UInt(value.parse().map_err(|_| invalid())?)
        }
        DatabaseValue::Decimal(value) if kind == "decimal" && value.len() <= 67 => {
            Value::from(value)
        }
        DatabaseValue::Real(value) if matches!(kind, "float" | "double") => {
            let parsed: f64 = value.parse().map_err(|_| invalid())?;
            if !parsed.is_finite() {
                return Err(invalid());
            }
            Value::Double(parsed)
        }
        DatabaseValue::Text(value)
            if matches!(
                kind,
                "char" | "varchar" | "tinytext" | "text" | "mediumtext" | "longtext"
            ) && value.len() <= MAX_CELL_BYTES =>
        {
            Value::from(value)
        }
        DatabaseValue::EngineText(value)
            if matches!(
                kind,
                "enum" | "set" | "json" | "date" | "time" | "datetime" | "timestamp"
            ) && value.len() <= MAX_CELL_BYTES =>
        {
            Value::from(value)
        }
        DatabaseValue::Binary(value)
            if matches!(
                kind,
                "bit" | "binary" | "varbinary" | "tinyblob" | "blob" | "mediumblob" | "longblob"
            ) =>
        {
            if value.len() > MAX_CELL_BYTES * 2
                || !value.len().is_multiple_of(2)
                || !value.bytes().all(|byte| byte.is_ascii_hexdigit())
            {
                return Err(invalid());
            }
            if kind == "bit" {
                Value::UInt(u64::from_str_radix(value, 16).map_err(|_| invalid())?)
            } else {
                let bytes = (0..value.len())
                    .step_by(2)
                    .map(|start| {
                        u8::from_str_radix(&value[start..start + 2], 16).map_err(|_| invalid())
                    })
                    .collect::<Result<_, _>>()?;
                Value::Bytes(bytes)
            }
        }
        _ => return Err(invalid()),
    };
    Ok(value)
}

fn is_integral(kind: &str) -> bool {
    matches!(
        kind,
        "tinyint" | "smallint" | "mediumint" | "int" | "bigint" | "year"
    )
}
