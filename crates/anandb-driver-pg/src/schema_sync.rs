//! Read-only planning for ordinary PostgreSQL views.

use anandb_core::DatabaseError;
use tokio_postgres::Client;

use crate::query_error;
use crate::schema::identifier;

pub(crate) async fn portable_view_definition(
    client: &Client,
    namespace: &str,
    name: &str,
) -> Result<Option<String>, DatabaseError> {
    let row = client
        .query_opt(
            "SELECT pg_catalog.pg_get_viewdef(c.oid, false)
               FROM pg_catalog.pg_class c
               JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
              WHERE n.nspname = $1 AND c.relname = $2
                AND c.relkind = 'v' AND c.reloptions IS NULL
                AND pg_catalog.has_schema_privilege(n.oid, 'USAGE')
                AND pg_catalog.current_schemas(true) = ARRAY['pg_catalog'::name, n.nspname]
                AND NOT EXISTS (SELECT 1 FROM pg_catalog.pg_depend d
                          WHERE d.classid = 'pg_catalog.pg_class'::regclass AND d.objid = c.oid
                            AND d.deptype = 'e')",
            &[&namespace, &name],
        )
        .await
        .map_err(query_error)?;
    row.map(|row| row.try_get(0).map_err(query_error))
        .transpose()
}

/// The body must come from PostgreSQL's catalog deparser under the same
/// effective search path that the generated script will use.
pub fn create_view_preview(
    namespace: &str,
    name: &str,
    columns: &[String],
    catalog_body: &str,
) -> Result<String, DatabaseError> {
    if columns.is_empty()
        || columns.len() > 2048
        || std::iter::once(namespace)
            .chain(std::iter::once(name))
            .chain(columns.iter().map(String::as_str))
            .any(|part| part.is_empty() || part.len() > 255 || part.contains('\0'))
        || catalog_body.trim().is_empty()
        || catalog_body.len() > anandb_core::MAX_CELL_BYTES
        || catalog_body.contains('\0')
    {
        return Err(DatabaseError::invalid("Invalid PostgreSQL view definition"));
    }
    let list = columns
        .iter()
        .map(|value| identifier(value))
        .collect::<Vec<_>>()
        .join(", ");
    let schema = identifier(namespace);
    let body = catalog_body.trim_end().trim_end_matches(';');
    let sql = format!(
        "BEGIN;\nSET LOCAL search_path TO pg_catalog, {schema};\nCREATE VIEW {schema}.{} ({list}) AS\n{body}\n;\nCOMMIT;\n",
        identifier(name),
    );
    if sql.len() > 256 * 1024 {
        return Err(DatabaseError::limit(
            "PostgreSQL view preview exceeds 256 KiB",
        ));
    }
    Ok(sql)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_transactional_view_with_exact_quoted_identifiers() {
        let plan = create_view_preview(
            "Space\"X",
            "select",
            &["值\"名".to_owned()],
            " SELECT 1 AS \"值\"\"名\";",
        )
        .unwrap();
        assert!(plan.contains("SET LOCAL search_path TO pg_catalog, \"Space\"\"X\";"));
        assert!(plan.contains("CREATE VIEW \"Space\"\"X\".\"select\" (\"值\"\"名\") AS"));
        assert!(plan.ends_with("\n;\nCOMMIT;\n"));
    }
}
