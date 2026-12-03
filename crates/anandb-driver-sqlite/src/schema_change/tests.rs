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

fn apply(db: &mut Connection, change: SchemaChange) -> ChangeResult<SchemaChangePlan> {
    let version = schema_version(db).unwrap();
    apply_change(
        db,
        change,
        version,
        &AtomicBool::new(false),
        &AtomicBool::new(false),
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
        &AtomicBool::new(false),
        &AtomicBool::new(false),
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
