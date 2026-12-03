use super::*;
use crate::query;
use tempfile::NamedTempFile;

fn fixture() -> (NamedTempFile, Connection) {
    let file = NamedTempFile::new().unwrap();
    let mut db = Connection::open(file.path()).unwrap();
    query::configure(&mut db).unwrap();
    db.execute_batch("CREATE TABLE original(id INTEGER PRIMARY KEY, value TEXT); INSERT INTO original VALUES (4, 'original');").unwrap();
    (file, db)
}

fn test_migration<'a>(
    backup: Option<&'a Path>,
    cancelled: &Arc<AtomicBool>,
) -> SchemaMigration<'a> {
    SchemaMigration {
        backup,
        closed: Arc::new(AtomicBool::new(false)),
        cancelled: Arc::clone(cancelled),
        deadline: Instant::now() + std::time::Duration::from_secs(5),
        progress: &|_| {},
    }
}

fn apply(db: &mut Connection, change: SchemaChange) -> ChangeResult<SchemaChangePlan> {
    let version = schema_version(db).unwrap();
    apply_change(
        db,
        change,
        version,
        test_migration(None, &Arc::new(AtomicBool::new(false))),
    )
}

#[test]
fn rename_keeps_views_and_data_and_rejects_stale_version() {
    let (_file, mut db) = fixture();
    db.execute("CREATE VIEW projected AS SELECT value FROM original", [])
        .unwrap();
    let plan = apply(
        &mut db,
        SchemaChange::RenameColumn {
            table: "original".into(),
            column: "value".into(),
            name: "quoted \"; -- 值".into(),
        },
    )
    .unwrap();
    assert!(plan.affected_objects.contains(&"projected".into()));
    assert_eq!(
        db.query_row("SELECT * FROM projected", [], |row| row.get::<_, String>(0))
            .unwrap(),
        "original"
    );
    let result = apply_change(
        &mut db,
        SchemaChange::DropObject {
            object_kind: SchemaObjectKind::View,
            name: "projected".into(),
        },
        plan.schema_version,
        test_migration(None, &Arc::new(AtomicBool::new(false))),
    );
    assert!(result.unwrap_err().contains("changed after preview"));
}

#[test]
fn edits_trigger_bodies_and_rolls_back_an_invalid_replacement() {
    let (_file, mut db) = fixture();
    db.execute("CREATE TABLE log(message TEXT)", []).unwrap();
    let define = |ddl: &str, replace| SchemaChange::DefineObject {
        object_kind: SchemaObjectKind::Trigger,
        name: "audit".into(),
        ddl: ddl.into(),
        replace,
    };
    apply(&mut db, define("CREATE TRIGGER audit AFTER INSERT ON original BEGIN INSERT INTO log VALUES ('hello;world'); INSERT INTO log VALUES ('second'); END;", false)).unwrap();
    assert!(apply(&mut db, define("CREATE TRIGGER audit AFTER INSERT ON original BEGIN SELECT 1; END; DROP TABLE original;", true)).is_err());
    db.execute("INSERT INTO original VALUES (5, 'test')", [])
        .unwrap();
    assert_eq!(
        db.query_row("SELECT group_concat(message) FROM log", [], |row| row
            .get::<_, String>(0))
            .unwrap(),
        "hello;world,second"
    );
}

#[test]
fn stores_expression_index_and_refuses_foreign_key_target_drop() {
    let (_file, mut db) = fixture();
    db.execute(
        "CREATE TABLE child(fid INTEGER REFERENCES original(id))",
        [],
    )
    .unwrap();
    let plan = apply(
        &mut db,
        SchemaChange::DefineObject {
            object_kind: SchemaObjectKind::Index,
            name: "lookup".into(),
            ddl:
                "CREATE UNIQUE INDEX lookup ON original (lower(value) DESC) WHERE value IS NOT NULL"
                    .into(),
            replace: false,
        },
    )
    .unwrap();
    assert!(plan.sql[0].contains("main.\"lookup\""));
    assert!(
        apply(
            &mut db,
            SchemaChange::DropObject {
                object_kind: SchemaObjectKind::Table,
                name: "original".into()
            }
        )
        .unwrap_err()
        .contains("foreign key")
    );
}

#[test]
fn rebuild_preserves_wal_snapshot_generated_values_constraints_sequence_and_objects() {
    let (file, mut db) = fixture();
    db.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE audit(message TEXT);
         CREATE TABLE users(
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             value TEXT COLLATE NOCASE NOT NULL DEFAULT 'x,y' CHECK(length(value)>0),
             derived TEXT GENERATED ALWAYS AS (value || ')') STORED);
         CREATE UNIQUE INDEX users_unique ON users(lower(value) DESC) WHERE value <> '';
         CREATE TRIGGER users_log AFTER INSERT ON users BEGIN INSERT INTO audit VALUES (NEW.value); END;
         INSERT INTO users(id,value) VALUES (5,'keep'), (88,'deleted');
         DELETE FROM users WHERE id = 88;"
    ).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let backup = directory.path().join("before.sqlite");
    let version = schema_version(&db).unwrap();
    let plan = apply_change(
        &mut db,
        SchemaChange::ReorderColumns {
            table: "users".into(),
            columns: vec!["derived".into(), "value".into(), "id".into()],
        },
        version,
        test_migration(Some(&backup), &Arc::new(AtomicBool::new(false))),
    )
    .unwrap();
    assert!(plan.requires_backup);
    assert!(
        plan.definition_after
            .as_ref()
            .unwrap()
            .contains("CHECK(length(value)>0)")
    );
    let backed_up = Connection::open(&backup).unwrap();
    let first_column = |db: &Connection| {
        db.query_row(
            "SELECT name FROM pragma_table_xinfo('users') WHERE cid = 0",
            [],
            |row| row.get::<_, String>(0),
        )
        .unwrap()
    };
    assert_eq!(first_column(&backed_up), "id");
    assert_eq!(first_column(&db), "derived");
    let get_values = |db: &Connection| {
        db.query_row(
            "SELECT id, value, derived FROM users WHERE id=5",
            [],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .unwrap()
    };
    assert_eq!(get_values(&db), get_values(&backed_up));
    assert_eq!(get_values(&db), (5, "keep".into(), "keep)".into()));
    assert!(
        db.execute("INSERT INTO users(value) VALUES ('KEEP')", [])
            .is_err()
    );
    assert!(
        db.execute("INSERT INTO users(value) VALUES ('')", [])
            .is_err()
    );
    db.execute("INSERT INTO users DEFAULT VALUES", []).unwrap();
    assert_eq!(db.last_insert_rowid(), 89);
    let reopened = Connection::open(file.path()).unwrap();
    assert_eq!(
        reopened
            .query_row("SELECT count(*) FROM audit", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        3
    );
}

#[test]
fn type_change_rolls_back_storage_class_coercion() {
    let (_file, mut db) = fixture();
    db.execute("UPDATE original SET value = '42'", []).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let backup = directory.path().join("rejected-change.db");
    let version = schema_version(&db).unwrap();
    let change = SchemaChange::ChangeColumnType {
        table: "original".into(),
        column: "value".into(),
        column_type: ColumnType::Integer,
    };
    let result = apply_change(
        &mut db,
        change,
        version,
        test_migration(Some(&backup), &Arc::new(AtomicBool::new(false))),
    );
    assert!(result.unwrap_err().contains("storage classes"));
    assert!(backup.is_file());
    assert_eq!(schema_version(&db).unwrap(), version);
    assert_eq!(
        db.query_row("SELECT typeof(value) FROM original", [], |row| row
            .get::<_, String>(0))
            .unwrap(),
        "text"
    );
}

#[test]
fn verifies_source_was_unchanged_after_backup_and_honors_precommit_cancel() {
    let (file, mut db) = fixture();
    let other = Connection::open(file.path()).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let backup = directory.path().join("racing-change.db");
    let version = schema_version(&db).unwrap();
    let cancelled = Arc::new(AtomicBool::new(false));
    let change = || SchemaChange::ReorderColumns {
        table: "original".into(),
        columns: vec!["value".into(), "id".into()],
    };
    let migration = SchemaMigration {
        progress: &|event| {
            if matches!(event, SchemaMigrationProgress::Backup { completed, total } if completed == total)
            {
                other
                    .execute("UPDATE original SET value='external edit'", [])
                    .unwrap();
            }
        },
        ..test_migration(Some(&backup), &cancelled)
    };
    assert!(
        apply_change(&mut db, change(), version, migration)
            .unwrap_err()
            .contains("changed while the backup")
    );
    assert!(backup.is_file());
    let second_backup = directory.path().join("cancelled.db");
    let migration = SchemaMigration {
        progress: &|event| {
            if matches!(
                event,
                SchemaMigrationProgress::Applying { completed: 1, .. }
            ) {
                cancelled.store(true, Ordering::Release);
            }
        },
        ..test_migration(Some(&second_backup), &cancelled)
    };
    assert!(
        apply_change(&mut db, change(), version, migration)
            .unwrap_err()
            .contains("cancelled")
    );
    assert!(db.is_autocommit());
    assert_eq!(schema_version(&db).unwrap(), version);
    assert_eq!(
        db.query_row("SELECT value FROM original", [], |row| row
            .get::<_, String>(0))
            .unwrap(),
        "external edit"
    );
}

#[test]
fn editing_full_definition_preserves_rows_and_requires_exact_data_mapping() {
    let (_file, mut db) = fixture();
    let directory = tempfile::tempdir().unwrap();
    let backup = directory.path().join("good.sqlite");
    let version = schema_version(&db).unwrap();
    let change = |ddl: &str| SchemaChange::ReplaceTableDefinition {
        table: "original".into(),
        ddl: ddl.into(),
    };
    let plan = apply_change(
        &mut db,
        change("CREATE TABLE original (value TEXT NOT NULL DEFAULT 'new', id INTEGER PRIMARY KEY, CHECK(length(value)>0))"),
        version,
        test_migration(Some(&backup), &Arc::new(AtomicBool::new(false))),
    ).unwrap();
    assert!(
        plan.definition_before
            .unwrap()
            .contains("id INTEGER PRIMARY KEY")
    );
    assert!(
        plan.definition_after
            .unwrap()
            .contains("CHECK(length(value)>0)")
    );
    db.execute("INSERT INTO original(id) VALUES (7)", [])
        .unwrap();
    assert_eq!(
        db.query_row("SELECT value FROM original WHERE id=7", [], |row| row
            .get::<_, String>(0))
            .unwrap(),
        "new"
    );
    let snapshot = crate::schema::read_main_schema(&mut db).unwrap();
    assert!(
        change("CREATE TABLE original (id INTEGER PRIMARY KEY, renamed TEXT)")
            .plan(&snapshot)
            .unwrap_err()
            .contains("map every column")
    );
    assert!(
        change("CREATE TABLE original AS SELECT * FROM sqlite_schema")
            .plan(&snapshot)
            .is_err()
    );
}

#[test]
fn rebuild_refuses_disabled_checks_and_rolls_back_a_new_check_failure() {
    let (_fixture, mut db) = fixture();
    db.execute_batch("PRAGMA ignore_check_constraints=ON")
        .unwrap();
    let temp = tempfile::tempdir().unwrap();
    let backup = temp.path().join("before.sqlite");
    let version = schema_version(&db).unwrap();
    let change = || SchemaChange::ReplaceTableDefinition {
        table: "original".into(),
        ddl: "CREATE TABLE original(id INTEGER PRIMARY KEY, value TEXT CHECK(value <> 'original'))"
            .into(),
    };
    let run = |db: &mut Connection| {
        apply_change(
            db,
            change(),
            version,
            test_migration(Some(&backup), &Arc::new(AtomicBool::new(false))),
        )
    };
    assert!(
        run(&mut db)
            .unwrap_err()
            .contains("ignore_check_constraints")
    );
    assert!(!backup.exists());
    db.execute_batch("PRAGMA ignore_check_constraints=OFF")
        .unwrap();
    assert!(
        run(&mut db)
            .unwrap_err()
            .contains("CHECK constraint failed")
    );
    assert!(backup.is_file());
    assert_eq!(schema_version(&db).unwrap(), version);
    assert_eq!(
        db.query_row("SELECT value FROM original", [], |row| row
            .get::<_, String>(0))
            .unwrap(),
        "original"
    );
}

#[test]
fn structured_index_preserves_term_order_and_rejects_statement_escape() {
    let (_file, mut db) = fixture();
    let change = |expression: &str| SchemaChange::DefineIndex {
        name: "lookup".into(),
        table: "original".into(),
        unique: true,
        predicate: Some("value IS NOT NULL".into()),
        replace: false,
        terms: vec![
            IndexTermDefinition {
                column: Some("id".into()),
                expression: None,
                descending: true,
            },
            IndexTermDefinition {
                column: None,
                expression: Some(expression.into()),
                descending: false,
            },
        ],
    };
    let snapshot = crate::schema::read_main_schema(&mut db).unwrap();
    assert!(
        change("lower(value)); DROP TABLE original; --")
            .plan(&snapshot)
            .is_err()
    );
    apply(&mut db, change("lower(value)")).unwrap();
    let snapshot = crate::schema::read_main_schema(&mut db).unwrap();
    let index = snapshot
        .objects
        .iter()
        .find(|object| object.name == "lookup")
        .unwrap()
        .index
        .as_ref()
        .unwrap();
    assert!(index.partial && index.unique);
    assert!(index.terms[0].descending);
    assert_eq!(index.terms[0].column.as_deref(), Some("id"));
    assert_eq!(index.terms[1].cid, -2);
}

#[test]
fn dropping_a_unique_index_cannot_strand_a_foreign_key() {
    let (_file, mut db) = fixture();
    db.execute_batch(
        "CREATE UNIQUE INDEX required_key ON original(value);
                     CREATE TABLE child(ref TEXT REFERENCES original(value));",
    )
    .unwrap();
    let result = apply(
        &mut db,
        SchemaChange::DropObject {
            name: "required_key".into(),
            object_kind: SchemaObjectKind::Index,
        },
    );
    assert!(result.unwrap_err().contains("foreign key mismatch"));
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM sqlite_schema WHERE name='required_key'",
            [],
            |row| row.get::<_, i32>(0)
        )
        .unwrap(),
        1
    );
}
