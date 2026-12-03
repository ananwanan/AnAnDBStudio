use std::collections::{BTreeMap, HashMap};

use anandb_core::{
    BrowseRequest, DatabaseError, Dialect, ForeignKey, SchemaColumn, SchemaObject,
    SchemaObjectKind, SchemaSnapshot,
};
use mysql_async::{Conn, Params, Row, Value, from_row_opt, prelude::*};

use crate::OperationError;

const MAX_OBJECTS: usize = 2048;
const MAX_DETAILS: usize = 16_384;
const MAX_METADATA_BYTES: usize = 4 * 1024 * 1024;

const SCHEMAS: &str = "NOT IN ('information_schema', 'performance_schema', 'mysql', 'sys')";
const TABLES: &str = "SELECT TABLE_SCHEMA, TABLE_NAME, TABLE_TYPE, ENGINE, TABLE_COLLATION
    , cc.CHARACTER_SET_NAME
    FROM information_schema.TABLES t LEFT JOIN information_schema.COLLATION_CHARACTER_SET_APPLICABILITY cc
    ON cc.COLLATION_NAME = t.TABLE_COLLATION";
const TABLE_COLUMNS: &str = "SELECT c.TABLE_SCHEMA, c.TABLE_NAME, c.COLUMN_NAME, c.COLUMN_TYPE,
    c.IS_NULLABLE, c.COLUMN_DEFAULT, pk.ORDINAL_POSITION, c.CHARACTER_SET_NAME,
    c.COLLATION_NAME, c.EXTRA
    FROM information_schema.COLUMNS c
    LEFT JOIN information_schema.KEY_COLUMN_USAGE pk ON pk.CONSTRAINT_SCHEMA = c.TABLE_SCHEMA
      AND pk.TABLE_SCHEMA = c.TABLE_SCHEMA AND pk.TABLE_NAME = c.TABLE_NAME
      AND pk.COLUMN_NAME = c.COLUMN_NAME AND pk.CONSTRAINT_NAME = 'PRIMARY'";
const FOREIGN_KEYS: &str = "SELECT TABLE_SCHEMA, TABLE_NAME, CONSTRAINT_NAME, COLUMN_NAME,
    REFERENCED_TABLE_SCHEMA, REFERENCED_TABLE_NAME, REFERENCED_COLUMN_NAME
    FROM information_schema.KEY_COLUMN_USAGE
    WHERE REFERENCED_TABLE_NAME IS NOT NULL AND TABLE_SCHEMA";

#[derive(Debug)]
pub(crate) struct TableMetadata {
    pub(crate) namespace: String,
    pub(crate) name: String,
    pub(crate) is_view: bool,
    pub(crate) engine: Option<String>,
    pub(crate) collation: Option<String>,
    pub(crate) charset: Option<String>,
}

#[derive(Debug)]
pub(crate) struct ColumnMetadata {
    pub(crate) name: String,
    pub(crate) type_name: String,
    pub(crate) nullable: bool,
    pub(crate) default_sql: Option<String>,
    pub(crate) primary_key_position: Option<u16>,
    pub(crate) extra: String,
}

type TableRow = (
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
);
type ColumnRow = (
    String,
    String,
    String,
    String,
    String,
    Option<String>,
    Option<u16>,
    Option<String>,
    Option<String>,
    String,
);
type ForeignKeyRow = (String, String, String, String, String, String, String);
type RelatedObjectRow = (String, String, Option<String>, Option<String>);
type IndexRow = (
    String,
    String,
    String,
    u8,
    u16,
    Option<String>,
    Option<String>,
    String,
    Option<u64>,
    Option<String>,
);

impl From<TableRow> for TableMetadata {
    fn from((namespace, name, table_type, engine, collation, charset): TableRow) -> Self {
        Self {
            namespace,
            name,
            is_view: table_type == "VIEW" || table_type == "SYSTEM VIEW",
            engine,
            collation,
            charset,
        }
    }
}

impl ColumnMetadata {
    fn from_row(
        (_, _, name, type_name, nullable, default_sql, pk, _, _, extra): ColumnRow,
    ) -> Self {
        Self {
            name,
            type_name,
            nullable: nullable == "YES",
            default_sql,
            primary_key_position: pk,
            extra,
        }
    }

    fn to_schema_column(&self) -> SchemaColumn {
        SchemaColumn {
            name: self.name.clone(),
            type_name: self.type_name.clone(),
            nullable: self.nullable,
            primary_key_position: self.primary_key_position,
            default_sql: self.default_sql.clone(),
        }
    }
}

pub(crate) async fn read(
    connection: &mut Conn,
    dialect: Dialect,
    version: (u16, u16, u16),
) -> Result<SchemaSnapshot, OperationError> {
    let mut budget = MAX_METADATA_BYTES;
    let namespaces = read_rows::<(String,)>(
        connection,
        &format!("SELECT SCHEMA_NAME FROM information_schema.SCHEMATA WHERE SCHEMA_NAME {SCHEMAS} ORDER BY SCHEMA_NAME"),
        vec![],
        MAX_OBJECTS,
        &mut budget,
    )
    .await?
    .into_iter()
    .map(|(name,)| name)
    .collect();
    let mut by_table = BTreeMap::new();
    for row in read_rows::<TableRow>(
        connection,
        &format!("{TABLES} WHERE TABLE_SCHEMA {SCHEMAS} ORDER BY TABLE_SCHEMA, TABLE_NAME"),
        vec![],
        MAX_OBJECTS,
        &mut budget,
    )
    .await?
    {
        let table = TableMetadata::from(row);
        let attributes = [
            ("engine", table.engine),
            ("collation", table.collation),
            ("charset", table.charset),
        ]
        .into_iter()
        .filter_map(|(name, value)| value.map(|value| (name.to_owned(), value)))
        .collect();
        let object = SchemaObject {
            namespace: table.namespace.clone(),
            name: table.name.clone(),
            kind: if table.is_view {
                SchemaObjectKind::View
            } else {
                SchemaObjectKind::Table
            },
            definition: None,
            columns: Vec::new(),
            parent: None,
            foreign_keys: Vec::new(),
            attributes,
        };
        by_table.insert((table.namespace, table.name), object);
    }

    for row in read_rows::<ColumnRow>(
        connection,
        &format!("{TABLE_COLUMNS} WHERE c.TABLE_SCHEMA {SCHEMAS} ORDER BY c.TABLE_SCHEMA, c.TABLE_NAME, c.ORDINAL_POSITION"),
        vec![],
        MAX_DETAILS,
        &mut budget,
    )
    .await?
    {
        if let Some(table) = by_table.get_mut(&(row.0.clone(), row.1.clone())) {
            for (key, value) in [("charset", row.7.as_ref()), ("collation", row.8.as_ref()), ("extra", Some(&row.9))] {
                if let Some(value) = value.filter(|text| !text.is_empty()) {
                    table.attributes.insert(format!("column.{}.{key}", row.2), value.clone());
                }
            }
            table.columns.push(ColumnMetadata::from_row(row).to_schema_column());
        }
    }

    let mut keys = BTreeMap::new();
    for (namespace, table, name, column, target_namespace, target_table, target_column) in read_rows::<ForeignKeyRow>(
        connection,
        &format!("{FOREIGN_KEYS} {SCHEMAS} ORDER BY TABLE_SCHEMA, TABLE_NAME, CONSTRAINT_NAME, ORDINAL_POSITION"),
        vec![],
        MAX_DETAILS,
        &mut budget,
    )
    .await?
    {
        let key = keys
            .entry((namespace, table, name.clone()))
            .or_insert_with(|| ForeignKey {
                name,
                target_namespace,
                target_table,
                source_columns: Vec::new(),
                target_columns: Vec::new(),
            });
        key.source_columns.push(column);
        key.target_columns.push(target_column);
    }
    for ((namespace, table, _), key) in keys {
        if let Some(object) = by_table.get_mut(&(namespace, table)) {
            object.foreign_keys.push(key);
        }
    }

    for (namespace, name, _, definition) in read_rows::<RelatedObjectRow>(
        connection,
        &format!("SELECT TABLE_SCHEMA, TABLE_NAME, NULL, VIEW_DEFINITION FROM information_schema.VIEWS WHERE TABLE_SCHEMA {SCHEMAS} ORDER BY TABLE_SCHEMA, TABLE_NAME"),
        vec![],
        by_table.len(),
        &mut budget,
    )
    .await?
    {
        if let Some(view) = by_table.get_mut(&(namespace, name)) {
            view.definition = definition;
        }
    }

    let mut objects: Vec<_> = by_table.into_values().collect();
    let expression = if dialect == Dialect::MySql && version >= (8, 0, 13) {
        "EXPRESSION"
    } else {
        "NULL"
    };
    let index_query = format!(
        "SELECT TABLE_SCHEMA, TABLE_NAME, INDEX_NAME, NON_UNIQUE, SEQ_IN_INDEX, COLUMN_NAME,
            COLLATION, INDEX_TYPE, SUB_PART, {expression} FROM information_schema.STATISTICS
         WHERE TABLE_SCHEMA {SCHEMAS} ORDER BY TABLE_SCHEMA, TABLE_NAME, INDEX_NAME, SEQ_IN_INDEX",
    );
    let mut indexes = BTreeMap::new();
    for (
        namespace,
        table,
        name,
        non_unique,
        position,
        column,
        direction,
        algorithm,
        prefix,
        expression,
    ) in
        read_rows::<IndexRow>(connection, &index_query, vec![], MAX_DETAILS, &mut budget).await?
    {
        let index = indexes
            .entry((namespace.clone(), table.clone(), name.clone()))
            .or_insert_with(|| SchemaObject {
                namespace,
                parent: Some(table),
                name,
                kind: SchemaObjectKind::Index,
                definition: None,
                columns: Vec::new(),
                foreign_keys: Vec::new(),
                attributes: BTreeMap::from([
                    ("unique".into(), (non_unique == 0).to_string()),
                    ("algorithm".into(), algorithm),
                ]),
            });
        for (key, value) in [
            ("column", column),
            ("direction", direction),
            ("prefix", prefix.map(|value| value.to_string())),
            ("expression", expression),
        ] {
            if let Some(value) = value {
                index
                    .attributes
                    .insert(format!("term.{position}.{key}"), value);
            }
        }
    }
    if indexes.len() + objects.len() > MAX_OBJECTS {
        return Err(DatabaseError::limit("MySQL catalog exceeds the 2048-object limit").into());
    }
    objects.extend(indexes.into_values());

    for (kind, select, scope, order_by) in [
        (
            SchemaObjectKind::Constraint,
            "SELECT TABLE_SCHEMA, CONSTRAINT_NAME, TABLE_NAME, CONSTRAINT_TYPE FROM information_schema.TABLE_CONSTRAINTS",
            "TABLE_SCHEMA",
            "TABLE_SCHEMA, TABLE_NAME, CONSTRAINT_NAME",
        ),
        (
            SchemaObjectKind::Trigger,
            "SELECT TRIGGER_SCHEMA, TRIGGER_NAME, EVENT_OBJECT_TABLE, ACTION_STATEMENT FROM information_schema.TRIGGERS",
            "TRIGGER_SCHEMA",
            "TRIGGER_SCHEMA, TRIGGER_NAME",
        ),
        (
            SchemaObjectKind::Event,
            "SELECT EVENT_SCHEMA, EVENT_NAME, NULL, EVENT_DEFINITION FROM information_schema.EVENTS",
            "EVENT_SCHEMA",
            "EVENT_SCHEMA, EVENT_NAME",
        ),
        (
            SchemaObjectKind::Function,
            "SELECT ROUTINE_SCHEMA, ROUTINE_NAME, NULL, ROUTINE_DEFINITION FROM information_schema.ROUTINES",
            "ROUTINE_SCHEMA",
            "ROUTINE_SCHEMA, ROUTINE_NAME",
        ),
        (
            SchemaObjectKind::Procedure,
            "SELECT ROUTINE_SCHEMA, ROUTINE_NAME, NULL, ROUTINE_DEFINITION FROM information_schema.ROUTINES",
            "ROUTINE_SCHEMA",
            "ROUTINE_SCHEMA, ROUTINE_NAME",
        ),
    ] {
        let routine_filter = match kind {
            SchemaObjectKind::Function => " AND ROUTINE_TYPE = 'FUNCTION'",
            SchemaObjectKind::Procedure => " AND ROUTINE_TYPE = 'PROCEDURE'",
            _ => "",
        };
        let sql = format!("{select} WHERE {scope} {SCHEMAS}{routine_filter} ORDER BY {order_by}");
        for (namespace, name, parent, definition) in read_rows::<RelatedObjectRow>(
            connection,
            &sql,
            vec![],
            MAX_OBJECTS - objects.len(),
            &mut budget,
        )
        .await?
        {
            objects.push(SchemaObject {
                namespace,
                name,
                kind,
                parent,
                definition,
                columns: Vec::new(),
                foreign_keys: Vec::new(),
                attributes: BTreeMap::new(),
            });
        }
    }
    Ok(SchemaSnapshot {
        namespaces,
        objects,
    })
}

pub(crate) async fn definition(
    connection: &mut impl Queryable,
    namespace: &str,
    kind: SchemaObjectKind,
    name: &str,
) -> Result<Option<String>, OperationError> {
    let (object_type, ddl_column) = match kind {
        SchemaObjectKind::Table => ("TABLE", "Create Table"),
        SchemaObjectKind::View => ("VIEW", "Create View"),
        SchemaObjectKind::Trigger => ("TRIGGER", "SQL Original Statement"),
        SchemaObjectKind::Function => ("FUNCTION", "Create Function"),
        SchemaObjectKind::Procedure => ("PROCEDURE", "Create Procedure"),
        SchemaObjectKind::Event => ("EVENT", "Create Event"),
        _ => return Ok(None),
    };
    let sql = format!("SHOW CREATE {object_type} {}", qualified(namespace, name)?);
    let row = connection.query_first::<Row, _>(sql).await?;
    let Some(row) = row else { return Ok(None) };
    let Some(index) = row.columns_ref().iter().position(|column| {
        column
            .name_ref()
            .eq_ignore_ascii_case(ddl_column.as_bytes())
    }) else {
        return Err(DatabaseError::invalid("Invalid MySQL SHOW CREATE response").into());
    };
    let ddl = row
        .get_opt::<Option<String>, _>(index)
        .transpose()
        .map_err(|_| DatabaseError::invalid("Invalid MySQL definition encoding"))?
        .flatten();
    if ddl
        .as_ref()
        .is_some_and(|text| text.len() > anandb_core::MAX_SQL_BYTES)
    {
        return Err(
            DatabaseError::limit("MySQL definition exceeds the application SQL limit").into(),
        );
    }
    Ok(ddl)
}

pub(crate) async fn table(
    connection: &mut impl Queryable,
    namespace: &str,
    name: &str,
) -> Result<(TableMetadata, Vec<ColumnMetadata>), OperationError> {
    identifier(namespace)?;
    identifier(name)?;
    let parameters = vec![Value::from(namespace), Value::from(name)];
    let mut budget = MAX_METADATA_BYTES;
    let table = read_rows::<TableRow>(
        connection,
        &format!("{TABLES} WHERE BINARY TABLE_SCHEMA = ? AND BINARY TABLE_NAME = ?"),
        parameters.clone(),
        1,
        &mut budget,
    )
    .await?
    .pop()
    .map(TableMetadata::from)
    .ok_or_else(|| DatabaseError::invalid("The selected MySQL table or view no longer exists"))?;
    let columns = read_rows::<ColumnRow>(
        connection,
        &format!("{TABLE_COLUMNS} WHERE BINARY c.TABLE_SCHEMA = ? AND BINARY c.TABLE_NAME = ? ORDER BY c.ORDINAL_POSITION"),
        parameters, 2048, &mut budget,
    )
    .await?
    .into_iter()
    .map(ColumnMetadata::from_row)
    .collect();
    Ok((table, columns))
}

async fn read_rows<T: FromRow>(
    connection: &mut impl Queryable,
    query: &str,
    mut parameters: Vec<Value>,
    limit: usize,
    budget: &mut usize,
) -> Result<Vec<T>, OperationError> {
    parameters.push(Value::UInt(limit as u64 + 1));
    let sql = format!("{query} LIMIT ?");
    let mut result = connection
        .exec_iter(sql, Params::Positional(parameters))
        .await?;
    let mut output = Vec::new();
    while let Some(row) = result.next().await? {
        let bytes = row_size(&row);
        if bytes > *budget || output.len() >= limit {
            return Err(OperationError::Application(DatabaseError::limit(
                "MySQL metadata exceeds the application snapshot limit",
            )));
        }
        *budget -= bytes;
        output.push(
            from_row_opt(row).map_err(|_| DatabaseError::invalid("Invalid MySQL metadata row"))?,
        );
    }
    result.drop_result().await?;
    Ok(output)
}

fn row_size(row: &Row) -> usize {
    (0..row.len())
        .filter_map(|index| row.as_ref(index))
        .map(|value| match value {
            Value::Bytes(bytes) => bytes.len() + 32,
            _ => 32,
        })
        .sum()
}

pub(crate) fn identifier(name: &str) -> Result<String, DatabaseError> {
    if name.is_empty() || name.len() > 256 || name.contains('\0') {
        return Err(DatabaseError::invalid("Invalid MySQL identifier"));
    }
    Ok(format!("`{}`", name.replace('`', "``")))
}

pub(crate) fn qualified(namespace: &str, name: &str) -> Result<String, DatabaseError> {
    Ok(format!("{}.{}", identifier(namespace)?, identifier(name)?))
}

pub(crate) struct BrowseStatement {
    pub(crate) sql: String,
    pub(crate) parameters: Vec<Value>,
}

pub(crate) async fn browse_statement(
    connection: &mut impl Queryable,
    request: &BrowseRequest,
) -> Result<BrowseStatement, OperationError> {
    let (_, columns) = table(connection, &request.namespace, &request.table).await?;
    let columns_by_name: HashMap<_, _> = columns
        .iter()
        .map(|column| (column.name.as_str(), column))
        .collect();
    let mut sql = format!(
        "SELECT * FROM {}",
        qualified(&request.namespace, &request.table)?
    );
    let mut parameters = Vec::new();
    if let Some(filter) = &request.filter {
        let column = columns_by_name
            .get(filter.column.as_str())
            .ok_or_else(|| DatabaseError::invalid("The selected filter column no longer exists"))?;
        let name = identifier(&column.name)?;
        match &filter.value {
            None => sql.push_str(&format!(" WHERE {name} IS NULL")),
            Some(value) => {
                let (parameter, expression) = filter_parameter(value, &column.type_name)?;
                sql.push_str(&format!(" WHERE {name} = {expression}"));
                parameters.push(parameter);
            }
        }
    }
    let mut order = Vec::new();
    if let Some(sort) = &request.sort {
        if !columns_by_name.contains_key(sort.column.as_str()) {
            return Err(DatabaseError::invalid("The selected sort column no longer exists").into());
        }
        let direction = if sort.descending { "DESC" } else { "ASC" };
        order.push(format!("{} {direction}", identifier(&sort.column)?));
    }
    let mut primary_key: Vec<_> = columns
        .iter()
        .filter_map(|column| {
            column
                .primary_key_position
                .map(|position| (position, column.name.as_str()))
        })
        .collect();
    primary_key.sort_unstable();
    for (_, name) in primary_key {
        if !request
            .sort
            .as_ref()
            .is_some_and(|sort| sort.column == name)
        {
            order.push(identifier(name)?);
        }
    }
    if !order.is_empty() {
        sql.push_str(&format!(" ORDER BY {}", order.join(", ")));
    }
    sql.push_str(" LIMIT ? OFFSET ?");
    parameters.push(Value::UInt(u64::from(request.limit)));
    parameters.push(Value::UInt(request.offset));
    Ok(BrowseStatement { sql, parameters })
}

fn filter_parameter(raw: &str, type_name: &str) -> Result<(Value, String), DatabaseError> {
    let kind = type_name.split(['(', ' ']).next().unwrap_or_default();
    let invalid = || DatabaseError::invalid("Filter value does not match the MySQL column type");
    let value = match kind {
        "tinyint" | "smallint" | "mediumint" | "int" | "bigint" | "year" => {
            if type_name.contains("unsigned") {
                Value::UInt(raw.parse().map_err(|_| invalid())?)
            } else {
                Value::Int(raw.parse().map_err(|_| invalid())?)
            }
        }
        "decimal" => {
            let sizes = type_name
                .strip_prefix("decimal(")
                .and_then(|value| value.split_once(')'))
                .and_then(|(sizes, _)| sizes.split_once(','));
            if let Some((precision, scale)) = sizes {
                let precision: u8 = precision.parse().map_err(|_| invalid())?;
                let scale: u8 = scale.parse().map_err(|_| invalid())?;
                if precision == 0 || precision > 65 || scale > 38 || scale > precision {
                    return Err(invalid());
                }
                let unsigned = raw.strip_prefix(['+', '-']).unwrap_or(raw);
                let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
                if whole.is_empty()
                    || whole.trim_start_matches('0').len() > usize::from(precision - scale)
                    || fraction.len() > usize::from(scale)
                    || !whole
                        .bytes()
                        .chain(fraction.bytes())
                        .all(|byte| byte.is_ascii_digit())
                {
                    return Err(invalid());
                }
                return Ok((
                    Value::from(raw),
                    format!("CAST(? AS DECIMAL({precision},{scale}))"),
                ));
            }
            return Err(invalid());
        }
        _ => Value::from(raw),
    };
    Ok((value, "?".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_are_quoted_independently_of_sql_mode() {
        assert_eq!(qualified("my.db", "a`b").unwrap(), "`my.db`.`a``b`");
        assert!(identifier("ab\0cd").is_err());
    }

    #[test]
    fn binds_unsigned_integer_and_full_decimal_without_float_coercion() {
        let (value, sql) = filter_parameter("18446744073709551615", "bigint unsigned").unwrap();
        assert_eq!(value, Value::UInt(u64::MAX));
        assert_eq!(sql, "?");
        let text = "12345678901234567890123456789012345678901234567890.12";
        let (value, sql) = filter_parameter(text, "decimal(65,10)").unwrap();
        assert_eq!(value, Value::from(text));
        assert_eq!(sql, "CAST(? AS DECIMAL(65,10))");
        assert!(filter_parameter("1.234", "decimal(10,2)").is_err());
    }
}
