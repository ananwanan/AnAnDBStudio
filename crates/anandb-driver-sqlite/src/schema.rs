//! Bounded, read-only SQLite schema discovery.
//!
//! Names are always passed as bound parameters, never interpolated as SQL.

use rusqlite::Connection;
use serde::Serialize;

use crate::SqliteError;

pub const MAX_SCHEMA_OBJECTS: usize = 2048;
pub const MAX_COLUMNS_PER_OBJECT: usize = 2048;
pub const MAX_SCHEMA_COLUMNS: usize = 16384;
const MAX_SCHEMA_DETAILS: usize = 16384;
pub const MAX_METADATA_TEXT_BYTES: usize = 65536;
pub const MAX_SCHEMA_TEXT_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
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
    pub collation: Option<String>,
    pub auto_increment: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaObject {
    pub kind: SchemaObjectKind,
    pub name: String,
    pub table_name: String,
    /// SQLite stores NULL for implicit indexes.
    pub ddl: Option<String>,
    /// The original DDL is required to round-trip expressions and constraints.
    pub requires_original_ddl: bool,
    pub table_options: Option<TableOptions>,
    pub index: Option<SchemaIndex>,
    pub foreign_keys: Vec<ForeignKeyColumn>,
    /// Only table and view objects have column metadata.
    pub columns: Vec<SchemaColumn>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TableOptions {
    pub table_type: String,
    pub strict: bool,
    pub without_rowid: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ForeignKeyColumn {
    pub id: i64,
    pub position: i64,
    pub target_table: String,
    pub source_column: String,
    pub target_column: Option<String>,
    pub on_update: String,
    pub on_delete: String,
    pub match_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaIndex {
    pub unique: bool,
    pub origin: String,
    pub partial: bool,
    pub terms: Vec<IndexTerm>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexTerm {
    /// SQLite uses -1 for rowid and -2 for expressions.
    pub cid: i64,
    pub column: Option<String>,
    pub descending: bool,
    pub collation: Option<String>,
    pub key: bool,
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

fn read_foreign_keys(
    connection: &Connection,
    table: &str,
    text_bytes: &mut usize,
    details: &mut usize,
) -> Result<Vec<ForeignKeyColumn>, SqliteError> {
    let mut statement = connection.prepare(
        r#"SELECT id, seq, "table", "from", "to", on_update, on_delete, "match"
         FROM pragma_foreign_key_list(?1, 'main') ORDER BY id, seq"#,
    )?;
    let mut rows = statement.query([table])?;
    let mut keys = Vec::new();
    while let Some(row) = rows.next()? {
        count_detail(details)?;
        let key = ForeignKeyColumn {
            id: row.get(0)?,
            position: row.get(1)?,
            target_table: row.get(2)?,
            source_column: row.get(3)?,
            target_column: row.get(4)?,
            on_update: row.get(5)?,
            on_delete: row.get(6)?,
            match_type: row.get(7)?,
        };
        for value in [
            key.target_table.as_str(),
            &key.source_column,
            key.target_column.as_deref().unwrap_or_default(),
            &key.on_update,
            &key.on_delete,
            &key.match_type,
        ] {
            check_text(value, text_bytes)?;
        }
        keys.push(key);
    }
    Ok(keys)
}

fn read_index(
    connection: &Connection,
    object: &SchemaObject,
    text_bytes: &mut usize,
    details: &mut usize,
) -> Result<SchemaIndex, SqliteError> {
    let mut index = connection.query_row(
        r#"SELECT "unique", origin, partial FROM pragma_index_list(?1, 'main') WHERE name = ?2"#,
        rusqlite::params![object.table_name, object.name],
        |row| {
            Ok(SchemaIndex {
                unique: row.get(0)?,
                origin: row.get(1)?,
                partial: row.get(2)?,
                terms: Vec::new(),
            })
        },
    )?;
    check_text(&index.origin, text_bytes)?;
    let mut statement = connection.prepare(
        r#"SELECT cid, name, "desc", coll, "key"
         FROM pragma_index_xinfo(?1, 'main') ORDER BY seqno"#,
    )?;
    let mut rows = statement.query([&object.name])?;
    while let Some(row) = rows.next()? {
        count_detail(details)?;
        let term = IndexTerm {
            cid: row.get(0)?,
            column: row.get(1)?,
            descending: row.get(2)?,
            collation: row.get(3)?,
            key: row.get(4)?,
        };
        for value in [&term.column, &term.collation].into_iter().flatten() {
            check_text(value, text_bytes)?;
        }
        index.terms.push(term);
    }
    Ok(index)
}

fn count_detail(details: &mut usize) -> Result<(), SqliteError> {
    if *details == MAX_SCHEMA_DETAILS {
        return Err(SqliteError::SchemaLimitExceeded(
            "SQLite schema has too many index terms and foreign key columns",
        ));
    }
    *details += 1;
    Ok(())
}

pub(crate) fn read_main_schema(connection: &mut Connection) -> Result<SchemaSnapshot, SqliteError> {
    // Keep object enumeration and per-table column discovery on one snapshot.
    // A DEFERRED read transaction also works for read-only SQLite handles.
    let transaction = connection.transaction().map_err(SqliteError::Database)?;
    let snapshot = read_schema_snapshot(&transaction)?;
    transaction.commit().map_err(SqliteError::Database)?;
    Ok(snapshot)
}

pub(crate) fn read_schema_snapshot(connection: &Connection) -> Result<SchemaSnapshot, SqliteError> {
    let schema_version = crate::browse::table::schema_version(connection)?;
    let mut objects = Vec::new();
    let mut text_bytes = 0usize;

    {
        let mut statement = connection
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
            let ddl: Option<String> = row.get(3)?;
            if let Some(value) = &ddl {
                check_text(value, &mut text_bytes)?;
            }
            objects.push(SchemaObject {
                kind,
                name,
                table_name,
                requires_original_ddl: ddl.is_some(),
                ddl,
                table_options: None,
                index: None,
                foreign_keys: Vec::new(),
                columns: Vec::new(),
            });
        }
    }

    let mut total_columns = 0usize;
    // The table-valued PRAGMA accepts bound table names (including quotes).
    // The second parameter pins discovery to "main" rather than TEMP.
    let mut details = 0;
    for object in &mut objects {
        if object.kind == SchemaObjectKind::Index {
            object.index = Some(read_index(
                connection,
                object,
                &mut text_bytes,
                &mut details,
            )?);
        }
        if object.kind == SchemaObjectKind::Table {
            let options = connection.query_row(
                "SELECT type, strict, wr FROM pragma_table_list(?1)
                 WHERE schema = 'main' AND name = ?1",
                [&object.name],
                |row| {
                    Ok(TableOptions {
                        table_type: row.get(0)?,
                        strict: row.get(1)?,
                        without_rowid: row.get(2)?,
                    })
                },
            )?;
            check_text(&options.table_type, &mut text_bytes)?;
            object.table_options = Some(options);
            object.foreign_keys =
                read_foreign_keys(connection, &object.name, &mut text_bytes, &mut details)?;
        }
        if !matches!(
            object.kind,
            SchemaObjectKind::Table | SchemaObjectKind::View
        ) {
            continue;
        }

        let mut statement = connection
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
            let (collation, auto_increment) = if object
                .table_options
                .as_ref()
                .is_some_and(|options| options.table_type == "table")
            {
                let (_, collation, _, _, auto_increment) =
                    connection.column_metadata(Some("main"), &object.name, &name)?;
                let collation = collation
                    .map(|name| {
                        name.to_str().map(str::to_owned).map_err(|error| {
                            SqliteError::Database(rusqlite::Error::Utf8Error(0, error))
                        })
                    })
                    .transpose()?;
                if let Some(value) = &collation {
                    check_text(value, &mut text_bytes)?;
                }
                (collation, Some(auto_increment))
            } else {
                (None, None)
            };
            object.columns.push(SchemaColumn {
                cid: row.get(0).map_err(SqliteError::Database)?,
                name,
                declared_type,
                not_null: not_null != 0,
                default_sql,
                primary_key_position: row.get(5).map_err(SqliteError::Database)?,
                hidden: row.get(6).map_err(SqliteError::Database)?,
                collation,
                auto_increment,
            });
            total_columns += 1;
        }
    }

    Ok(SchemaSnapshot {
        schema: "main".to_owned(),
        objects,
        schema_version,
    })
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
    fn retains_raw_definitions_and_dependency_metadata() {
        let fixture = Fixture::new(
            "CREATE TABLE parent (code TEXT PRIMARY KEY) STRICT, WITHOUT ROWID;
             CREATE TABLE child (id INTEGER PRIMARY KEY AUTOINCREMENT,
                 code TEXT COLLATE NOCASE CHECK(length(code) > 0),
                 FOREIGN KEY(code) REFERENCES parent ON DELETE CASCADE);
             CREATE UNIQUE INDEX expression ON child(lower(code) DESC) WHERE code IS NOT NULL;",
        );
        let mut db = SqliteDatabase::open_existing(&fixture.file, OpenMode::ReadOnly).unwrap();
        let snapshot = db.read_schema().unwrap();
        assert_eq!(snapshot.schema_version, 3);
        let parent = snapshot
            .objects
            .iter()
            .find(|object| object.name == "parent")
            .unwrap();
        let options = parent.table_options.as_ref().unwrap();
        assert!(options.strict && options.without_rowid);
        let child = snapshot
            .objects
            .iter()
            .find(|object| object.name == "child")
            .unwrap();
        assert!(child.requires_original_ddl);
        assert_eq!(child.columns[0].auto_increment, Some(true));
        assert_eq!(child.columns[1].auto_increment, Some(false));
        assert_eq!(child.columns[1].collation.as_deref(), Some("NOCASE"));
        let ddl = child.ddl.as_deref().unwrap();
        assert!(ddl.contains("AUTOINCREMENT") && ddl.contains("COLLATE NOCASE CHECK"));
        let key = &child.foreign_keys[0];
        assert_eq!(key.target_table, "parent");
        assert_eq!(key.target_column, None);
        assert_eq!(key.on_delete, "CASCADE");
        let index = snapshot
            .objects
            .iter()
            .find(|object| object.name == "expression")
            .unwrap();
        let metadata = index.index.as_ref().unwrap();
        assert!(metadata.partial && metadata.unique);
        assert_eq!(metadata.terms[0].cid, -2);
        assert!(metadata.terms[0].key && metadata.terms[0].descending);
        assert!(
            index
                .ddl
                .as_deref()
                .unwrap()
                .contains("WHERE code IS NOT NULL")
        );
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
