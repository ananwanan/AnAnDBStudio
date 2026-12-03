//! Bounded, read-only SQLite schema discovery.
//!
//! Names are always passed as bound parameters, never interpolated as SQL.

use rusqlite::Connection;
use serde::Serialize;

use crate::SqliteError;

pub const MAX_SCHEMA_OBJECTS: usize = 2048;
pub const MAX_COLUMNS_PER_OBJECT: usize = 2048;
pub const MAX_SCHEMA_COLUMNS: usize = 16384;
pub const MAX_METADATA_TEXT_BYTES: usize = 65536;
pub const MAX_SCHEMA_TEXT_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_SCHEMA_RELATION_ENTRIES: usize = 16384;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SchemaObjectKind {
    Table,
    View,
    Index,
    Trigger,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaColumn {
    pub cid: i64,
    pub name: String,
    pub declared_type: String,
    pub not_null: bool,
    pub default_sql: Option<String>,
    pub primary_key_position: i64,
    /// 0 = normal, 1 = hidden virtual-table column, 2/3 = generated.
    pub hidden: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaForeignKey {
    pub id: i64,
    pub sequence: i64,
    pub referenced_table: String,
    pub from_column: String,
    pub to_column: Option<String>,
    pub on_update: String,
    pub on_delete: String,
    pub match_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaIndexTerm {
    pub sequence: i64,
    /// -1 is rowid, -2 is an expression; neither is a named column.
    pub cid: i64,
    pub name: Option<String>,
    pub descending: bool,
    pub collation: Option<String>,
    pub key: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaIndex {
    pub name: String,
    pub unique: bool,
    pub origin: String,
    pub partial: bool,
    pub terms: Vec<SchemaIndexTerm>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaTableOptions {
    pub table_type: String,
    pub without_rowid: bool,
    pub strict: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaObject {
    pub kind: SchemaObjectKind,
    pub name: String,
    pub table_name: String,
    /// Original SQL is retained verbatim; SQLite-generated indexes have no DDL.
    pub raw_ddl: Option<String>,
    /// PRAGMA metadata does not fully parse SQL expressions or dependencies.
    pub ddl_requires_review: bool,
    pub table_options: Option<SchemaTableOptions>,
    pub foreign_keys: Vec<SchemaForeignKey>,
    pub indexes: Vec<SchemaIndex>,
    /// Only table/view objects have column metadata in M1.3.
    pub columns: Vec<SchemaColumn>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaSnapshot {
    pub schema: String,
    pub schema_version: i64,
    pub objects: Vec<SchemaObject>,
}

fn check_text(value: &str, used: &mut usize) -> Result<(), SqliteError> {
    if value.len() > MAX_METADATA_TEXT_BYTES
        || *used > MAX_SCHEMA_TEXT_BYTES.saturating_sub(value.len())
    {
        return Err(SqliteError::SchemaLimitExceeded(
            "SQLite schema metadata field exceeds the size limit",
        ));
    }
    *used += value.len();
    Ok(())
}

pub(crate) fn read_main_schema(connection: &mut Connection) -> Result<SchemaSnapshot, SqliteError> {
    // Keep object enumeration and per-table column discovery on one snapshot.
    // A DEFERRED read transaction also works for read-only SQLite handles.
    let transaction = connection.transaction().map_err(SqliteError::Database)?;
    let schema_version = transaction
        .query_row("PRAGMA main.schema_version", [], |row| row.get(0))
        .map_err(SqliteError::Database)?;
    let mut objects = Vec::new();
    let mut text_bytes = 0usize;

    {
        let mut statement = transaction
            .prepare(
                "SELECT type, name, tbl_name, sql
                 FROM main.sqlite_schema
                 WHERE type IN ('table', 'view', 'index', 'trigger')
                 ORDER BY CASE type
                    WHEN 'table' THEN 0 WHEN 'view' THEN 1
                    WHEN 'index' THEN 2 ELSE 3 END,
                    name COLLATE BINARY
                 LIMIT ?1",
            )
            .map_err(SqliteError::Database)?;
        let mut rows = statement
            .query([MAX_SCHEMA_OBJECTS as i64 + 1])
            .map_err(SqliteError::Database)?;

        while let Some(row) = rows.next().map_err(SqliteError::Database)? {
            if objects.len() == MAX_SCHEMA_OBJECTS {
                return Err(SqliteError::SchemaLimitExceeded(
                    "SQLite schema has too many objects",
                ));
            }

            let raw_kind: String = row.get(0).map_err(SqliteError::Database)?;
            let kind = match raw_kind.as_str() {
                "table" => SchemaObjectKind::Table,
                "view" => SchemaObjectKind::View,
                "index" => SchemaObjectKind::Index,
                "trigger" => SchemaObjectKind::Trigger,
                _ => return Err(SqliteError::Database(rusqlite::Error::InvalidQuery)),
            };
            let name: String = row.get(1).map_err(SqliteError::Database)?;
            let table_name: String = row.get(2).map_err(SqliteError::Database)?;
            check_text(&name, &mut text_bytes)?;
            check_text(&table_name, &mut text_bytes)?;
            let raw_ddl: Option<String> = row.get(3).map_err(SqliteError::Database)?;
            if let Some(ddl) = &raw_ddl {
                check_text(ddl, &mut text_bytes)?;
            }
            objects.push(SchemaObject {
                kind,
                name,
                table_name,
                ddl_requires_review: raw_ddl.is_some(),
                raw_ddl,
                table_options: None,
                foreign_keys: Vec::new(),
                indexes: Vec::new(),
                columns: Vec::new(),
            });
        }
    }

    let mut total_columns = 0usize;
    // The table-valued PRAGMA accepts bound table names (including quotes).
    // The second parameter pins discovery to "main" rather than TEMP.
    for object in &mut objects {
        if !matches!(
            object.kind,
            SchemaObjectKind::Table | SchemaObjectKind::View
        ) {
            continue;
        }

        let mut statement = transaction
            .prepare(
                "SELECT cid, name, type, \"notnull\", dflt_value, pk, hidden
                 FROM pragma_table_xinfo(?1, ?2)
                 ORDER BY cid",
            )
            .map_err(SqliteError::Database)?;
        let mut rows = statement
            .query(rusqlite::params![object.name, "main"])
            .map_err(SqliteError::Database)?;
        while let Some(row) = rows.next().map_err(SqliteError::Database)? {
            if object.columns.len() == MAX_COLUMNS_PER_OBJECT || total_columns == MAX_SCHEMA_COLUMNS
            {
                return Err(SqliteError::SchemaLimitExceeded(
                    "SQLite schema has too many columns",
                ));
            }
            let name: String = row.get(1).map_err(SqliteError::Database)?;
            let declared_type: String = row.get(2).map_err(SqliteError::Database)?;
            let default_sql: Option<String> = row.get(4).map_err(SqliteError::Database)?;
            check_text(&name, &mut text_bytes)?;
            check_text(&declared_type, &mut text_bytes)?;
            if let Some(value) = &default_sql {
                check_text(value, &mut text_bytes)?;
            }
            let not_null: i64 = row.get(3).map_err(SqliteError::Database)?;
            object.columns.push(SchemaColumn {
                cid: row.get(0).map_err(SqliteError::Database)?,
                name,
                declared_type,
                not_null: not_null != 0,
                default_sql,
                primary_key_position: row.get(5).map_err(SqliteError::Database)?,
                hidden: row.get(6).map_err(SqliteError::Database)?,
            });
            total_columns += 1;
        }
    }

    let mut relation_entries = 0;
    for object in &mut objects {
        if object.kind != SchemaObjectKind::Table {
            continue;
        }
        read_table_details(&transaction, object, &mut text_bytes, &mut relation_entries)?;
    }
    transaction.commit().map_err(SqliteError::Database)?;
    Ok(SchemaSnapshot {
        schema: "main".to_owned(),
        schema_version,
        objects,
    })
}

fn relation_entry(count: &mut usize) -> Result<(), SqliteError> {
    if *count >= MAX_SCHEMA_RELATION_ENTRIES {
        return Err(SqliteError::SchemaLimitExceeded(
            "SQLite schema has too many foreign key or index entries",
        ));
    }
    *count += 1;
    Ok(())
}

fn read_table_details(
    connection: &Connection,
    object: &mut SchemaObject,
    text_bytes: &mut usize,
    count: &mut usize,
) -> Result<(), SqliteError> {
    let options = connection
        .query_row(
            "SELECT type, wr, strict FROM pragma_table_list WHERE schema = 'main' AND name = ?1",
            [&object.name],
            |row| {
                Ok(SchemaTableOptions {
                    table_type: row.get(0)?,
                    without_rowid: row.get::<_, i64>(1)? != 0,
                    strict: row.get::<_, i64>(2)? != 0,
                })
            },
        )
        .map_err(SqliteError::Database)?;
    check_text(&options.table_type, text_bytes)?;
    object.table_options = Some(options);

    let mut statement = connection
        .prepare(
            r#"SELECT id, seq, "table", "from", "to", on_update, on_delete, "match"
               FROM pragma_foreign_key_list(?1, 'main') ORDER BY id, seq"#,
        )
        .map_err(SqliteError::Database)?;
    let mut rows = statement.query([&object.name]).map_err(SqliteError::Database)?;
    while let Some(row) = rows.next().map_err(SqliteError::Database)? {
        relation_entry(count)?;
        let entry = SchemaForeignKey {
            id: row.get(0).map_err(SqliteError::Database)?,
            sequence: row.get(1).map_err(SqliteError::Database)?,
            referenced_table: row.get(2).map_err(SqliteError::Database)?,
            from_column: row.get(3).map_err(SqliteError::Database)?,
            to_column: row.get(4).map_err(SqliteError::Database)?,
            on_update: row.get(5).map_err(SqliteError::Database)?,
            on_delete: row.get(6).map_err(SqliteError::Database)?,
            match_name: row.get(7).map_err(SqliteError::Database)?,
        };
        for value in [
            &entry.referenced_table,
            &entry.from_column,
            &entry.on_update,
            &entry.on_delete,
            &entry.match_name,
        ] {
            check_text(value, text_bytes)?;
        }
        if let Some(value) = &entry.to_column {
            check_text(value, text_bytes)?;
        }
        object.foreign_keys.push(entry);
    }

    let mut statement = connection
        .prepare(
            r#"SELECT name, "unique", origin, partial
               FROM pragma_index_list(?1, 'main') ORDER BY name COLLATE BINARY"#,
        )
        .map_err(SqliteError::Database)?;
    let mut rows = statement.query([&object.name]).map_err(SqliteError::Database)?;
    while let Some(row) = rows.next().map_err(SqliteError::Database)? {
        relation_entry(count)?;
        let mut index = SchemaIndex {
            name: row.get(0).map_err(SqliteError::Database)?,
            unique: row.get::<_, i64>(1).map_err(SqliteError::Database)? != 0,
            origin: row.get(2).map_err(SqliteError::Database)?,
            partial: row.get::<_, i64>(3).map_err(SqliteError::Database)? != 0,
            terms: Vec::new(),
        };
        check_text(&index.name, text_bytes)?;
        check_text(&index.origin, text_bytes)?;
        let mut terms = connection
            .prepare(
                r#"SELECT seqno, cid, name, "desc", coll, "key"
                   FROM pragma_index_xinfo(?1, 'main') ORDER BY seqno"#,
            )
            .map_err(SqliteError::Database)?;
        let mut term_rows = terms.query([&index.name]).map_err(SqliteError::Database)?;
        while let Some(term) = term_rows.next().map_err(SqliteError::Database)? {
            relation_entry(count)?;
            let entry = SchemaIndexTerm {
                sequence: term.get(0).map_err(SqliteError::Database)?,
                cid: term.get(1).map_err(SqliteError::Database)?,
                name: term.get(2).map_err(SqliteError::Database)?,
                descending: term.get::<_, i64>(3).map_err(SqliteError::Database)? != 0,
                collation: term.get(4).map_err(SqliteError::Database)?,
                key: term.get::<_, i64>(5).map_err(SqliteError::Database)? != 0,
            };
            for value in [&entry.name, &entry.collation].into_iter().flatten() {
                check_text(value, text_bytes)?;
            }
            index.terms.push(entry);
        }
        object.indexes.push(index);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{OpenMode, SqliteDatabase};
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static NEXT_ID: AtomicU64 = AtomicU64::new(0);

    struct Fixture {
        dir: PathBuf,
        file: PathBuf,
    }

    impl Fixture {
        fn new(sql: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock is valid")
                .as_nanos();
            let dir = std::env::temp_dir().join(format!(
                "anandb-m13-{}-{}-{nanos}",
                std::process::id(),
                NEXT_ID.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&dir).unwrap();
            let file = dir.join("schema.sqlite");
            let db = Connection::open(&file).unwrap();
            db.execute_batch(sql).unwrap();
            drop(db);
            Self { dir, file }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn discovers_quoted_names_indexes_triggers_views_and_generated_columns() {
        let fixture = Fixture::new(
            r#"
            CREATE TABLE "a""b" (
                id INTEGER PRIMARY KEY,
                "v""x" TEXT NOT NULL DEFAULT 'x',
                derived TEXT GENERATED ALWAYS AS ("v""x" || '!') STORED
            );
            CREATE INDEX "i""x" ON "a""b"("v""x");
            CREATE VIEW "v""q" AS SELECT id AS "we""ird" FROM "a""b";
            CREATE TRIGGER "tr""x" AFTER INSERT ON "a""b"
                BEGIN SELECT 1; END;
            "#,
        );
        let mut db = SqliteDatabase::open_existing(&fixture.file, OpenMode::ReadOnly).unwrap();
        let snapshot = db.read_schema().unwrap();
        assert_eq!(snapshot.schema, "main");
        assert_eq!(snapshot.objects.len(), 4);

        let table = &snapshot.objects[0];
        assert_eq!(table.kind, SchemaObjectKind::Table);
        assert_eq!(table.name, "a\"b");
        assert_eq!(table.columns.len(), 3);
        assert_eq!(table.columns[0].primary_key_position, 1);
        assert_eq!(table.columns[1].name, "v\"x");
        assert!(table.columns[1].not_null);
        assert_eq!(table.columns[1].default_sql.as_deref(), Some("'x'"));
        assert_eq!(table.columns[2].hidden, 3);

        let view = &snapshot.objects[1];
        assert_eq!(view.kind, SchemaObjectKind::View);
        assert_eq!(view.name, "v\"q");
        assert_eq!(view.columns[0].name, "we\"ird");
        assert_eq!(snapshot.objects[2].kind, SchemaObjectKind::Index);
        assert_eq!(snapshot.objects[2].table_name, "a\"b");
        assert!(snapshot.objects[2].columns.is_empty());
        assert_eq!(snapshot.objects[3].kind, SchemaObjectKind::Trigger);
        assert_eq!(snapshot.objects[3].table_name, "a\"b");
        db.close().unwrap();
    }

    #[test]
    fn includes_without_rowid_composite_keys_and_internal_autoindexes() {
        let fixture = Fixture::new(
            "CREATE TABLE composite (first TEXT, second INTEGER, PRIMARY KEY(first, second)) WITHOUT ROWID;
             CREATE TABLE unique_items (code TEXT UNIQUE);",
        );
        let mut db = SqliteDatabase::open_existing(&fixture.file, OpenMode::ReadWrite).unwrap();
        let snapshot = db.read_schema().unwrap();
        let composite = snapshot
            .objects
            .iter()
            .find(|o| o.name == "composite")
            .unwrap();
        assert_eq!(composite.columns[0].primary_key_position, 1);
        assert_eq!(composite.columns[1].primary_key_position, 2);
        assert!(snapshot.objects.iter().any(|o| {
            o.kind == SchemaObjectKind::Index && o.name.starts_with("sqlite_autoindex_")
        }));
        db.close().unwrap();
    }

    #[test]
    fn preserves_ddl_and_reads_composite_foreign_keys_and_expression_indexes() {
        let fixture = Fixture::new(
            "CREATE TABLE parent(a TEXT, b INTEGER, PRIMARY KEY(a,b)) WITHOUT ROWID, STRICT;
             CREATE TABLE child(a TEXT COLLATE NOCASE, b INTEGER CHECK(b > 0),
                 FOREIGN KEY(a,b) REFERENCES parent(a,b) ON DELETE CASCADE,
                 UNIQUE(a,b));
             CREATE INDEX expression_idx ON child(lower(a) DESC) WHERE b > 0;
             CREATE TABLE seq(id INTEGER PRIMARY KEY AUTOINCREMENT);",
        );
        let mut db = SqliteDatabase::open_existing(&fixture.file, OpenMode::ReadOnly).unwrap();
        let snapshot = db.read_schema().unwrap();
        assert!(snapshot.schema_version > 0);
        let parent = snapshot.objects.iter().find(|o| o.name == "parent").unwrap();
        let options = parent.table_options.as_ref().unwrap();
        assert!(options.without_rowid && options.strict);
        let child = snapshot.objects.iter().find(|o| o.name == "child").unwrap();
        assert_eq!(child.foreign_keys.len(), 2);
        assert_eq!(child.foreign_keys[0].id, child.foreign_keys[1].id);
        assert_eq!(child.foreign_keys[1].sequence, 1);
        assert_eq!(child.foreign_keys[0].on_delete, "CASCADE");
        assert!(child.raw_ddl.as_deref().unwrap().contains("CHECK(b > 0)"));
        assert!(child.ddl_requires_review);
        assert!(child.indexes.iter().any(|i| i.unique && i.origin == "u"));
        let index = child.indexes.iter().find(|i| i.name == "expression_idx").unwrap();
        assert!(index.partial);
        assert!(index.terms.iter().any(|t| t.cid == -2 && t.descending && t.key));
        let seq = snapshot.objects.iter().find(|o| o.name == "seq").unwrap();
        assert!(seq.raw_ddl.as_deref().unwrap().contains("AUTOINCREMENT"));
    }

    #[test]
    fn rejects_oversized_metadata_without_truncating_it() {
        let huge = "x".repeat(MAX_METADATA_TEXT_BYTES + 1);
        let sql = format!("CREATE TABLE \"{huge}\" (id INTEGER);");
        let fixture = Fixture::new(&sql);
        let mut db = SqliteDatabase::open_existing(&fixture.file, OpenMode::ReadOnly).unwrap();
        assert!(matches!(
            db.read_schema(),
            Err(SqliteError::SchemaLimitExceeded(_))
        ));
        db.close().unwrap();
    }
}
