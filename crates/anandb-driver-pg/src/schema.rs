use std::collections::HashMap;

use anandb_core::{
    BrowseRequest, DatabaseError, ForeignKey, SchemaColumn, SchemaObject, SchemaObjectKind as Kind,
    SchemaSnapshot,
};
use futures_util::{TryStreamExt, pin_mut};
use tokio_postgres::types::ToSql;
use tokio_postgres::{Client, Row};

use crate::query_error;

const MAX_OBJECTS: usize = 2048;
const MAX_DETAILS: usize = 16384;
const MAX_BYTES: usize = 4 * 1024 * 1024;

const OBJECTS: &str = "
WITH allowed AS (
    SELECT oid, nspname FROM pg_catalog.pg_namespace
    WHERE nspname !~ '^pg_' AND nspname <> 'information_schema'
      AND pg_catalog.has_schema_privilege(oid, 'USAGE')
), objects AS (
    SELECT n.nspname, c.relname AS name, c.relkind::text AS kind, c.oid::text AS id,
           CASE c.relkind
              WHEN 'v' THEN pg_catalog.pg_get_viewdef(c.oid)
              WHEN 'm' THEN pg_catalog.pg_get_viewdef(c.oid)
              WHEN 'i' THEN pg_catalog.pg_get_indexdef(c.oid)
              WHEN 'I' THEN pg_catalog.pg_get_indexdef(c.oid)
           END AS definition,
           p.relname AS parent
    FROM pg_catalog.pg_class c JOIN allowed n ON n.oid = c.relnamespace
    LEFT JOIN pg_catalog.pg_index i ON i.indexrelid = c.oid
    LEFT JOIN pg_catalog.pg_class p ON p.oid = i.indrelid
    WHERE c.relkind IN ('r','p','f','v','m','i','I','S')
    UNION ALL
    SELECT n.nspname, t.tgname, 'trigger', t.oid::text,
           pg_catalog.pg_get_triggerdef(t.oid), c.relname
    FROM pg_catalog.pg_trigger t JOIN pg_catalog.pg_class c ON c.oid = t.tgrelid
    JOIN allowed n ON n.oid = c.relnamespace
    WHERE NOT t.tgisinternal
    UNION ALL
    SELECT n.nspname, p.proname || '(' || pg_catalog.pg_get_function_identity_arguments(p.oid) || ')',
           CASE WHEN p.prokind = 'p' THEN 'procedure' ELSE 'function' END,
           p.oid::text, pg_catalog.pg_get_functiondef(p.oid), NULL
    FROM pg_catalog.pg_proc p JOIN allowed n ON n.oid = p.pronamespace
    WHERE p.prokind IN ('f','p','w')
    UNION ALL
    SELECT n.nspname, t.typname, CASE WHEN t.typtype = 'e' THEN 'enum' ELSE 'domain' END,
           t.oid::text, NULL, NULL
    FROM pg_catalog.pg_type t JOIN allowed n ON n.oid = t.typnamespace
    WHERE t.typtype IN ('e','d')
    UNION ALL
    SELECT n.nspname, k.conname, 'constraint', k.oid::text,
           pg_catalog.pg_get_constraintdef(k.oid), COALESCE(c.relname, t.typname)
    FROM pg_catalog.pg_constraint k JOIN allowed n ON n.oid = k.connamespace
    LEFT JOIN pg_catalog.pg_class c ON c.oid = k.conrelid
    LEFT JOIN pg_catalog.pg_type t ON t.oid = k.contypid
    UNION ALL
    SELECT n.nspname, e.extname, 'extension', e.oid::text, e.extversion, NULL
    FROM pg_catalog.pg_extension e JOIN allowed n ON n.oid = e.extnamespace
)
SELECT nspname, name, kind, id, definition, parent FROM objects
ORDER BY nspname, kind, name, id LIMIT 2049";

const COLUMNS: &str = "
SELECT c.oid::text, a.attname, pg_catalog.format_type(a.atttypid, a.atttypmod),
       NOT a.attnotnull, COALESCE(pg_catalog.array_position(i.indkey::smallint[], a.attnum) - pg_catalog.array_lower(i.indkey::smallint[], 1) + 1, 0),
       pg_catalog.pg_get_expr(d.adbin,d.adrelid)
FROM pg_catalog.pg_attribute a
JOIN pg_catalog.pg_class c ON c.oid = a.attrelid
JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
LEFT JOIN pg_catalog.pg_index i ON i.indrelid = a.attrelid AND i.indisprimary
LEFT JOIN pg_catalog.pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum
WHERE n.nspname !~ '^pg_' AND n.nspname <> 'information_schema'
  AND pg_catalog.has_schema_privilege(n.oid, 'USAGE')
  AND a.attnum > 0 AND NOT a.attisdropped AND c.relkind IN ('r','p','f','v','m')
ORDER BY c.oid, a.attnum LIMIT 16385";

const FOREIGN_KEYS: &str = "
SELECT k.conrelid::text, k.conname, n2.nspname, c2.relname,
       ARRAY(SELECT a.attname::text FROM unnest(k.conkey) WITH ORDINALITY s(num, pos)
             JOIN pg_catalog.pg_attribute a ON a.attrelid = k.conrelid AND a.attnum = s.num ORDER BY s.pos),
       ARRAY(SELECT a.attname::text FROM unnest(k.confkey) WITH ORDINALITY s(num, pos)
             JOIN pg_catalog.pg_attribute a ON a.attrelid = k.confrelid AND a.attnum = s.num ORDER BY s.pos)
FROM pg_catalog.pg_constraint k
JOIN pg_catalog.pg_class c ON c.oid = k.conrelid
JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
JOIN pg_catalog.pg_class c2 ON c2.oid = k.confrelid
JOIN pg_catalog.pg_namespace n2 ON n2.oid = c2.relnamespace
WHERE k.contype = 'f' AND n.nspname !~ '^pg_' AND n.nspname <> 'information_schema'
  AND pg_catalog.has_schema_privilege(n.oid, 'USAGE')
ORDER BY k.conrelid, k.oid LIMIT 16385";

struct Budget(usize);

impl Budget {
    fn text(&mut self, value: &str) -> Result<(), DatabaseError> {
        self.0 += value.len();
        if self.0 > MAX_BYTES || value.len() > anandb_core::MAX_CELL_BYTES {
            return Err(DatabaseError::limit(
                "PostgreSQL metadata exceeds the snapshot limit",
            ));
        }
        Ok(())
    }

    fn texts<'a>(
        &mut self,
        values: impl IntoIterator<Item = &'a str>,
    ) -> Result<(), DatabaseError> {
        for value in values {
            self.text(value)?;
        }
        Ok(())
    }
}

fn read<T: for<'a> tokio_postgres::types::FromSql<'a>>(
    row: &Row,
    index: usize,
) -> Result<T, DatabaseError> {
    row.try_get(index).map_err(query_error)
}

async fn read_catalog(
    client: &Client,
    sql: &str,
    limit: usize,
    mut accept: impl FnMut(Row) -> Result<(), DatabaseError>,
) -> Result<(), DatabaseError> {
    let stream = client
        .query_raw(sql, std::iter::empty::<&(dyn ToSql + Sync)>())
        .await
        .map_err(query_error)?;
    pin_mut!(stream);
    let mut count = 0;
    while let Some(row) = stream.as_mut().try_next().await.map_err(query_error)? {
        count += 1;
        if count > limit {
            return Err(DatabaseError::limit(
                "PostgreSQL catalog has too many entries",
            ));
        }
        accept(row)?;
    }
    Ok(())
}

pub async fn discover(client: &Client) -> Result<SchemaSnapshot, DatabaseError> {
    let mut namespaces = Vec::new();
    let mut budget = Budget(0);
    read_catalog(
        client,
        "SELECT nspname FROM pg_catalog.pg_namespace
         WHERE nspname !~ '^pg_' AND nspname <> 'information_schema'
           AND pg_catalog.has_schema_privilege(oid, 'USAGE')
         ORDER BY nspname LIMIT 2049",
        MAX_OBJECTS,
        |row| {
            let name: String = read(&row, 0)?;
            budget.text(&name)?;
            namespaces.push(name);
            Ok(())
        },
    )
    .await?;
    let mut objects = Vec::new();
    let mut relations = HashMap::new();
    read_catalog(client, OBJECTS, MAX_OBJECTS, |row| {
        let kind = match read::<String>(&row, 2)?.as_str() {
            "r" | "p" | "f" => Kind::Table,
            "v" => Kind::View,
            "m" => Kind::MaterializedView,
            "i" | "I" => Kind::Index,
            "S" => Kind::Sequence,
            "trigger" => Kind::Trigger,
            "function" => Kind::Function,
            "procedure" => Kind::Procedure,
            "enum" => Kind::Enum,
            "domain" => Kind::Domain,
            "constraint" => Kind::Constraint,
            "extension" => Kind::Extension,
            _ => {
                return Err(DatabaseError::invalid(
                    "Unknown PostgreSQL catalog object kind",
                ));
            }
        };
        if matches!(kind, Kind::Table | Kind::View | Kind::MaterializedView) {
            relations.insert(read::<String>(&row, 3)?, objects.len());
        }
        let object = SchemaObject {
            namespace: read(&row, 0)?,
            name: read(&row, 1)?,
            kind,
            definition: read(&row, 4)?,
            columns: Vec::new(),
            parent: read(&row, 5)?,
            foreign_keys: Vec::new(),
            attributes: Default::default(),
        };
        budget.texts([object.namespace.as_str(), &object.name])?;
        budget.texts(
            [object.definition.as_deref(), object.parent.as_deref()]
                .into_iter()
                .flatten(),
        )?;
        objects.push(object);
        Ok(())
    })
    .await?;
    read_catalog(client, COLUMNS, MAX_DETAILS, |row| {
        let relation: String = read(&row, 0)?;
        if let Some(&index) = relations.get(&relation) {
            let position: i32 = read(&row, 4)?;
            let column = SchemaColumn {
                name: read(&row, 1)?,
                type_name: read(&row, 2)?,
                nullable: read(&row, 3)?,
                primary_key_position: u16::try_from(position)
                    .ok()
                    .filter(|&position| position > 0),
                default_sql: read(&row, 5)?,
            };
            budget.texts([column.name.as_str(), &column.type_name])?;
            budget.texts(column.default_sql.as_deref())?;
            objects[index].columns.push(column);
        }
        Ok(())
    })
    .await?;
    read_catalog(client, FOREIGN_KEYS, MAX_DETAILS, |row| {
        let relation: String = read(&row, 0)?;
        if let Some(&index) = relations.get(&relation) {
            let key = ForeignKey {
                name: read(&row, 1)?,
                target_namespace: read(&row, 2)?,
                target_table: read(&row, 3)?,
                source_columns: read(&row, 4)?,
                target_columns: read(&row, 5)?,
            };
            budget.texts([key.name.as_str(), &key.target_namespace, &key.target_table])?;
            budget.texts(
                key.source_columns
                    .iter()
                    .chain(&key.target_columns)
                    .map(String::as_str),
            )?;
            objects[index].foreign_keys.push(key);
        }
        Ok(())
    })
    .await?;
    Ok(SchemaSnapshot {
        namespaces,
        objects,
    })
}

pub(crate) fn identifier(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\"\""))
}

pub(crate) fn qualified(namespace: &str, name: &str) -> Result<String, DatabaseError> {
    if [namespace, name]
        .into_iter()
        .any(|value| value.is_empty() || value.len() > 63 || value.contains('\0'))
    {
        return Err(DatabaseError::invalid("Invalid PostgreSQL identifier"));
    }
    Ok(format!("{}.{}", identifier(namespace), identifier(name)))
}

pub async fn browse_sql(
    client: &Client,
    request: &BrowseRequest,
) -> Result<(String, Option<String>), DatabaseError> {
    if [&request.namespace, &request.table]
        .into_iter()
        .any(|name| name.is_empty() || name.len() > 255 || name.contains('\0'))
    {
        return Err(DatabaseError::invalid("Invalid PostgreSQL relation name"));
    }
    let rows = client.query(
        "SELECT a.attname, COALESCE(pg_catalog.array_position(i.indkey::smallint[], a.attnum) - pg_catalog.array_lower(i.indkey::smallint[], 1) + 1, 0)
         FROM pg_catalog.pg_attribute a
         JOIN pg_catalog.pg_class c ON c.oid = a.attrelid
         JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
         LEFT JOIN pg_catalog.pg_index i ON i.indrelid = a.attrelid AND i.indisprimary
         WHERE n.nspname = $1 AND c.relname = $2 AND c.relkind IN ('r','p','f','v','m')
           AND a.attnum > 0 AND NOT a.attisdropped
         ORDER BY a.attnum LIMIT 2049",
        &[&request.namespace, &request.table],
    ).await.map_err(query_error)?;
    if rows.is_empty() || rows.len() > 2048 {
        return Err(DatabaseError::invalid(
            "PostgreSQL relation is missing or has no browsable fields",
        ));
    }
    let mut columns = Vec::with_capacity(rows.len());
    let mut primary_key = Vec::new();
    for row in rows {
        let name: String = read(&row, 0)?;
        let position: i32 = read(&row, 1)?;
        if position > 0 {
            primary_key.push((position, name.clone()));
        }
        columns.push(name);
    }
    let mut sql = format!(
        "SELECT * FROM {}.{}",
        identifier(&request.namespace),
        identifier(&request.table)
    );
    let mut filter_value = None;
    if let Some(filter) = &request.filter {
        if !columns.contains(&filter.column) {
            return Err(DatabaseError::invalid(
                "PostgreSQL filter column does not exist",
            ));
        }
        let field = identifier(&filter.column);
        if let Some(value) = &filter.value {
            sql.push_str(&format!(" WHERE {field}::text = $3"));
            filter_value = Some(value.clone());
        } else {
            sql.push_str(&format!(" WHERE {field} IS NULL"));
        }
    }
    let mut order = Vec::new();
    if let Some(sort) = &request.sort {
        if !columns.contains(&sort.column) {
            return Err(DatabaseError::invalid(
                "PostgreSQL sort column does not exist",
            ));
        }
        // Using text for arbitrary extension types avoids requiring a btree operator class.
        order.push(format!(
            "{}::text {}",
            identifier(&sort.column),
            if sort.descending { "DESC" } else { "ASC" }
        ));
    }
    primary_key.sort_unstable_by_key(|(position, _)| *position);
    order.extend(primary_key.into_iter().map(|(_, name)| identifier(&name)));
    if !order.is_empty() {
        sql.push_str(&format!(" ORDER BY {}", order.join(", ")));
    }
    sql.push_str(" LIMIT $1 OFFSET $2");
    Ok((sql, filter_value))
}
