//! PostgreSQL primary-key edits with optimistic original-row verification.

use std::collections::BTreeMap;

use anandb_core::{DatabaseError, DatabaseValue, ErrorKind, MAX_CELL_BYTES, MAX_SQL_BYTES};
use serde::{Deserialize, Serialize};
use tokio_postgres::types::ToSql;
use tokio_postgres::{Client, GenericClient};

use crate::{query_error, schema, values};

pub const MAX_EDIT_BYTES: usize = 1024 * 1024;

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

#[derive(Serialize)]
struct Field {
    name: String,
    type_oid: u32,
    type_name: String,
    nullable: bool,
    key_position: i32,
    expression: Option<String>,
    generated: bool,
    identity: bool,
    physical_position: i16,
}

#[derive(Serialize)]
struct TableToken {
    oid: u32,
    namespace: String,
    table: String,
    fields: Vec<Field>,
    constraints: Vec<(String, String)>,
}

async fn inspect(
    connection: &impl GenericClient,
    namespace: &str,
    table: &str,
) -> Result<TableToken, DatabaseError> {
    let oid: u32 = connection.query_opt(
        "SELECT t.oid FROM pg_catalog.pg_class t
         JOIN pg_catalog.pg_namespace s ON s.oid = t.relnamespace
         WHERE s.nspname = $1 AND t.relname = $2 AND t.relkind = 'r' AND NOT t.relispartition
           AND s.nspname !~ '^pg_' AND s.nspname <> 'information_schema'
           AND NOT EXISTS (SELECT 1 FROM pg_catalog.pg_inherits i WHERE i.inhparent = t.oid OR i.inhrelid = t.oid)
           AND NOT EXISTS (SELECT 1 FROM pg_catalog.pg_trigger g WHERE g.tgrelid = t.oid AND NOT g.tgisinternal)
           AND NOT EXISTS (SELECT 1 FROM pg_catalog.pg_rewrite r WHERE r.ev_class = t.oid)",
        &[&namespace, &table],
    ).await.map_err(query_error)?
        .ok_or_else(|| DatabaseError::invalid("Grid edits require an ordinary PostgreSQL table without inheritance, rewrite rules or custom triggers"))?
        .try_get(0).map_err(query_error)?;

    let rows = connection
        .query(
            "SELECT a.attname, a.atttypid, pg_catalog.format_type(a.atttypid,a.atttypmod),
                NOT a.attnotnull, COALESCE(pg_catalog.array_position(i.indkey::smallint[], a.attnum)
                    - pg_catalog.array_lower(i.indkey::smallint[], 1) + 1, 0),
                pg_catalog.pg_get_expr(d.adbin,d.adrelid),
                a.attgenerated <> '', a.attidentity <> '', a.attnum
         FROM pg_catalog.pg_attribute a
         LEFT JOIN pg_catalog.pg_index i ON i.indrelid = a.attrelid AND i.indisprimary
         LEFT JOIN pg_catalog.pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum
         WHERE a.attrelid = $1 AND a.attnum > 0 AND NOT a.attisdropped
         ORDER BY a.attnum LIMIT 513",
            &[&oid],
        )
        .await
        .map_err(query_error)?;
    if rows.is_empty() || rows.len() > 512 {
        return Err(DatabaseError::limit(
            "PostgreSQL relation has an unsupported column count",
        ));
    }
    let fields = rows
        .iter()
        .map(|row| {
            Ok(Field {
                name: row.try_get(0)?,
                type_oid: row.try_get(1)?,
                type_name: row.try_get(2)?,
                nullable: row.try_get(3)?,
                key_position: row.try_get(4)?,
                expression: row.try_get(5)?,
                generated: row.try_get(6)?,
                identity: row.try_get(7)?,
                physical_position: row.try_get(8)?,
            })
        })
        .collect::<Result<Vec<_>, tokio_postgres::Error>>()
        .map_err(query_error)?;
    let keys: Vec<&Field> = fields
        .iter()
        .filter(|field| field.key_position > 0)
        .collect();
    if keys.is_empty()
        || keys
            .iter()
            .any(|field| field.nullable || cast_type(field.type_oid).is_none())
    {
        return Err(DatabaseError::invalid(
            "Grid edits require a supported non-null PostgreSQL primary key",
        ));
    }
    let rows = connection
        .query(
            "SELECT conname, pg_catalog.pg_get_constraintdef(oid)
         FROM pg_catalog.pg_constraint WHERE conrelid = $1 ORDER BY conname, oid LIMIT 513",
            &[&oid],
        )
        .await
        .map_err(query_error)?;
    if rows.len() > 512 {
        return Err(DatabaseError::limit(
            "PostgreSQL relation has too many constraints",
        ));
    }
    let constraints = rows
        .iter()
        .map(|row| Ok((row.try_get(0)?, row.try_get(1)?)))
        .collect::<Result<Vec<_>, tokio_postgres::Error>>()
        .map_err(query_error)?;
    Ok(TableToken {
        oid,
        namespace: namespace.to_owned(),
        table: table.to_owned(),
        fields,
        constraints,
    })
}

fn serialize_token(token: &TableToken) -> Result<String, DatabaseError> {
    let mut definitions = Vec::new();
    for field in &token.fields {
        let mut column = format!("{} {}", schema::identifier(&field.name), field.type_name);
        if field.identity {
            column.push_str(" GENERATED BY DEFAULT AS IDENTITY");
        } else if let Some(expression) = &field.expression {
            if field.generated {
                column.push_str(&format!(" GENERATED ALWAYS AS ({expression}) STORED"));
            } else {
                column.push_str(&format!(" DEFAULT {expression}"));
            }
        }
        if !field.nullable {
            column.push_str(" NOT NULL");
        }
        definitions.push(column);
    }
    definitions.extend(
        token.constraints.iter().map(|(name, constraint)| {
            format!("CONSTRAINT {} {constraint}", schema::identifier(name))
        }),
    );
    // The exact catalog record participates in comparison even when the preview omits a detail.
    let version = serde_json::to_string(token)
        .map_err(|_| DatabaseError::invalid("Cannot encode table version"))?;
    let version = version.replace("*/", "*\\u002f");
    let result = format!(
        "/* PostgreSQL catalog preview (selected attributes) \n{version} \n*/\nCREATE TABLE {} (\n  {}\n);",
        schema::qualified(&token.namespace, &token.table)?,
        definitions.join(",\n  "),
    );
    if result.len() > MAX_CELL_BYTES {
        return Err(DatabaseError::limit(
            "PostgreSQL table definition exceeds the edit limit",
        ));
    }
    Ok(result)
}

pub(crate) async fn table_token(
    client: &Client,
    namespace: &str,
    table: &str,
) -> Result<String, DatabaseError> {
    schema::qualified(namespace, table)?;
    serialize_token(&inspect(client, namespace, table).await?)
}

pub(crate) async fn apply(
    client: &mut Client,
    request: EditRequest,
) -> Result<EditSummary, DatabaseError> {
    if request.changes.is_empty()
        || request.changes.len() > 64
        || request.expected_definition.is_empty()
        || request.expected_definition.len() > MAX_SQL_BYTES
    {
        return Err(DatabaseError::invalid(
            "A PostgreSQL edit batch requires a version and 1–64 changes",
        ));
    }
    let target = schema::qualified(&request.namespace, &request.table)?;
    let transaction = client.transaction().await.map_err(query_error)?;
    transaction
        .batch_execute(&format!("LOCK TABLE ONLY {target} IN ROW EXCLUSIVE MODE"))
        .await
        .map_err(query_error)?;
    let token = inspect(&transaction, &request.namespace, &request.table).await?;
    if serialize_token(&token)? != request.expected_definition {
        return Err(DatabaseError::invalid(
            "The PostgreSQL table definition changed after review",
        ));
    }
    let mut keys: Vec<_> = token
        .fields
        .iter()
        .enumerate()
        .filter(|(_, field)| field.key_position > 0)
        .collect();
    keys.sort_unstable_by_key(|(_, field)| field.key_position);

    let mut summary = EditSummary::default();
    for change in request.changes {
        match change {
            RowChange::Insert { values } => {
                let (fields, params) = assignments(&values, &token.fields)?;
                let sql = if fields.is_empty() {
                    format!("INSERT INTO {target} DEFAULT VALUES")
                } else {
                    let columns = fields
                        .iter()
                        .map(|field| schema::identifier(&field.name))
                        .collect::<Vec<_>>()
                        .join(", ");
                    let placeholders = fields
                        .iter()
                        .enumerate()
                        .map(|(i, field)| parameter(i + 1, field))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("INSERT INTO {target} ({columns}) VALUES ({placeholders})")
                };
                one_row(&transaction, &sql, params).await?;
                summary.inserted += 1;
            }
            RowChange::Update { original, values } => {
                if values.is_empty() {
                    return Err(DatabaseError::invalid(
                        "No PostgreSQL update fields were provided",
                    ));
                }
                let key =
                    lock_original(&transaction, &target, &keys, &original, token.fields.len())
                        .await?;
                let (fields, mut params) = assignments(&values, &token.fields)?;
                let updates = fields
                    .iter()
                    .enumerate()
                    .map(|(i, field)| {
                        format!(
                            "{} = {}",
                            schema::identifier(&field.name),
                            parameter(i + 1, field)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                let condition = predicate(&keys, params.len());
                params.extend(key);
                one_row(
                    &transaction,
                    &format!("UPDATE ONLY {target} SET {updates} WHERE {condition}"),
                    params,
                )
                .await?;
                summary.updated += 1;
            }
            RowChange::Delete { original } => {
                let key =
                    lock_original(&transaction, &target, &keys, &original, token.fields.len())
                        .await?;
                let condition = predicate(&keys, 0);
                one_row(
                    &transaction,
                    &format!("DELETE FROM ONLY {target} WHERE {condition}"),
                    key,
                )
                .await?;
                summary.deleted += 1;
            }
        }
    }
    transaction.commit().await.map_err(query_error)?;
    Ok(summary)
}

fn assignments<'a>(
    updates: &BTreeMap<String, DatabaseValue>,
    fields: &'a [Field],
) -> Result<(Vec<&'a Field>, Vec<Option<String>>), DatabaseError> {
    let mut selected = Vec::with_capacity(updates.len());
    let mut parameters = Vec::with_capacity(updates.len());
    for (name, value) in updates {
        let field = fields
            .iter()
            .find(|field| field.name == *name)
            .ok_or_else(|| DatabaseError::invalid("A target PostgreSQL field no longer exists"))?;
        if field.generated || field.identity {
            return Err(DatabaseError::invalid(
                "Generated and identity columns are read-only in the grid",
            ));
        }
        parameters.push(bind(value, field)?);
        selected.push(field);
    }
    Ok((selected, parameters))
}

fn predicate(keys: &[(usize, &Field)], first: usize) -> String {
    keys.iter()
        .enumerate()
        .map(|(index, (_, field))| {
            format!(
                "{} = {}",
                schema::identifier(&field.name),
                parameter(first + index + 1, field)
            )
        })
        .collect::<Vec<_>>()
        .join(" AND ")
}

fn parameter(position: usize, field: &Field) -> String {
    let kind = cast_type(field.type_oid).unwrap_or("text");
    format!("(${position}::pg_catalog.text)::pg_catalog.{kind}")
}

async fn lock_original(
    transaction: &impl GenericClient,
    target: &str,
    keys: &[(usize, &Field)],
    original: &[DatabaseValue],
    column_count: usize,
) -> Result<Vec<Option<String>>, DatabaseError> {
    if original.len() != column_count {
        return Err(DatabaseError::invalid(
            "A full original PostgreSQL row is required",
        ));
    }
    let values = keys
        .iter()
        .map(|&(position, field)| {
            let key = bind(&original[position], field)?;
            if key.is_none() {
                return Err(DatabaseError::invalid(
                    "PostgreSQL primary-key values cannot be NULL",
                ));
            }
            Ok(key)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let refs = sql_params(&values);
    let condition = predicate(keys, 0);
    let row = transaction
        .query_opt(
            &format!("SELECT * FROM ONLY {target} WHERE {condition} FOR UPDATE"),
            &refs,
        )
        .await
        .map_err(query_error)?
        .ok_or_else(|| {
            DatabaseError::new(
                ErrorKind::QueryFailed,
                "PostgreSQL row was removed or its identity changed",
            )
        })?;
    if values::decode_row(&row)? != original {
        return Err(DatabaseError::new(
            ErrorKind::QueryFailed,
            "PostgreSQL row changed since it was loaded",
        ));
    }
    Ok(values)
}

async fn one_row(
    transaction: &impl GenericClient,
    sql: &str,
    values: Vec<Option<String>>,
) -> Result<(), DatabaseError> {
    let modified = transaction
        .execute(sql, &sql_params(&values))
        .await
        .map_err(query_error)?;
    if modified != 1 {
        return Err(DatabaseError::new(
            ErrorKind::QueryFailed,
            "PostgreSQL mutation did not affect exactly one row",
        ));
    }
    Ok(())
}

fn sql_params(values: &[Option<String>]) -> Vec<&(dyn ToSql + Sync)> {
    values
        .iter()
        .map(|value| value as &(dyn ToSql + Sync))
        .collect()
}

fn bind(value: &DatabaseValue, field: &Field) -> Result<Option<String>, DatabaseError> {
    use DatabaseValue as Value;
    let kind = cast_type(field.type_oid)
        .ok_or_else(|| DatabaseError::invalid("This PostgreSQL type is read-only in the grid"))?;
    let invalid = || DatabaseError::invalid("The PostgreSQL value does not match its column type");
    let text = match (kind, value) {
        (_, Value::Null) => return Ok(None),
        ("bool", Value::Boolean(value)) => value.to_string(),
        ("int2" | "int4" | "int8", Value::Integer(value)) => value.clone(),
        ("oid", Value::UnsignedInteger(value)) => value.clone(),
        ("numeric", Value::Decimal(value) | Value::Integer(value)) => value.clone(),
        ("float4" | "float8", Value::Real(value)) => value.clone(),
        ("text" | "varchar" | "bpchar" | "name", Value::Text(value)) => value.clone(),
        (
            "uuid" | "date" | "time" | "timestamp" | "timestamptz" | "json" | "jsonb",
            Value::EngineText(value) | Value::Text(value),
        ) => value.clone(),
        ("bytea", Value::Binary(value))
            if value.len().is_multiple_of(2) && value.bytes().all(|b| b.is_ascii_hexdigit()) =>
        {
            format!("\\x{value}")
        }
        _ => return Err(invalid()),
    };
    if text.len() > 2 * MAX_CELL_BYTES || text.contains('\0') {
        return Err(invalid());
    }
    Ok(Some(text))
}

fn cast_type(oid: u32) -> Option<&'static str> {
    match oid {
        16 => Some("bool"),
        17 => Some("bytea"),
        19 => Some("name"),
        20 => Some("int8"),
        21 => Some("int2"),
        23 => Some("int4"),
        25 => Some("text"),
        26 => Some("oid"),
        114 => Some("json"),
        700 => Some("float4"),
        701 => Some("float8"),
        1042 => Some("bpchar"),
        1043 => Some("varchar"),
        1082 => Some("date"),
        1083 => Some("time"),
        1114 => Some("timestamp"),
        1184 => Some("timestamptz"),
        1700 => Some("numeric"),
        2950 => Some("uuid"),
        3802 => Some("jsonb"),
        _ => None,
    }
}
