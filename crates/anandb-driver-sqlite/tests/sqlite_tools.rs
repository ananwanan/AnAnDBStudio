use std::{
    path::Path,
    thread,
    time::{Duration, Instant},
};

use anandb_driver_sqlite::{
    OpenMode, SqliteDatabase,
    browse::TableRequest,
    tools::{
        Conflict, DumpMode, Encoding, Maintenance, RecordFormat, RecordOptions, Status,
        TaskRegistry, TaskSnapshot, ToolRequest,
    },
    worker::ConnectionWorker,
};
use rusqlite::Connection;

fn fixture(path: &Path, sql: &str) -> Connection {
    let db = Connection::open(path).unwrap();
    db.execute_batch(sql).unwrap();
    db
}

fn worker(path: &Path) -> ConnectionWorker {
    ConnectionWorker::new(SqliteDatabase::open_existing(path, OpenMode::ReadWrite).unwrap())
        .unwrap()
}

fn run(worker: &ConnectionWorker, jobs: &TaskRegistry, request: ToolRequest) -> TaskSnapshot {
    let id = worker
        .start_tool(jobs, "sqlite-1".to_owned(), request, 2_000)
        .unwrap();
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        let task = jobs
            .list()
            .unwrap()
            .into_iter()
            .find(|task| task.id == id)
            .unwrap();
        if !matches!(task.status, Status::Queued | Status::Running) {
            return task;
        }
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(2));
    }
}

fn done(task: TaskSnapshot) -> anandb_driver_sqlite::tools::TaskOutput {
    assert_eq!(
        task.status,
        Status::Completed,
        "{}: {:?}",
        task.kind,
        task.error
    );
    task.output.unwrap()
}

fn format(format: RecordFormat) -> RecordOptions {
    RecordOptions {
        format,
        encoding: Encoding::Utf8,
        delimiter: None,
        null_token: "\\N".into(),
        header: true,
        spreadsheet_safe: false,
        quote: Default::default(),
        escape: Default::default(),
    }
}

fn table(name: &str) -> TableRequest {
    TableRequest {
        schema: "main".into(),
        table: name.into(),
        sort: None,
        filter: None,
    }
}

#[test]
fn records_round_trip_formats_and_exact_values() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("input.sqlite");
    let db = fixture(
        &path,
        r#"
        CREATE TABLE source(id INTEGER, title TEXT, binary BLOB, optional TEXT, empty TEXT);
        INSERT INTO source VALUES(9223372036854775807, '猫,"quoted"'||char(10)||'🐈', X'01FF', NULL, '');
        INSERT INTO source VALUES(-9223372036854775808, '\N', X'', '\B1234', 'text');
    "#,
    );
    let worker = worker(&path);
    let jobs = TaskRegistry::default();

    for file_format in [
        RecordFormat::Csv,
        RecordFormat::Tsv,
        RecordFormat::Json,
        RecordFormat::JsonLines,
    ] {
        let out = dir
            .path()
            .join(format!("export.{}", file_format.extension()));
        let result = run(
            &worker,
            &jobs,
            ToolRequest::ExportTable {
                table: table("source"),
                columns: Vec::new(),
                options: format(file_format),
                path: out.clone(),
            },
        );
        assert_eq!(done(result).rows, 2);

        db.execute_batch("DROP TABLE IF EXISTS copy; CREATE TABLE copy(id INTEGER, title TEXT, binary BLOB, optional TEXT, empty TEXT)").unwrap();
        let preview = run(
            &worker,
            &jobs,
            ToolRequest::ImportRecords {
                table: "copy".into(),
                columns: Vec::new(),
                conflict: Conflict::Abort,
                options: format(file_format),
                path: out.clone(),
                preview: true,
            },
        );
        let report = done(preview);
        assert_eq!(
            report.columns,
            ["id", "title", "binary", "optional", "empty"]
        );
        assert_eq!(report.rows, 2);
        let result = run(
            &worker,
            &jobs,
            ToolRequest::ImportRecords {
                table: "copy".into(),
                columns: Vec::new(),
                conflict: Conflict::Abort,
                options: format(file_format),
                path: out,
                preview: false,
            },
        );
        assert_eq!(done(result).rows, 2);

        for order in [
            "source EXCEPT SELECT * FROM copy",
            "copy EXCEPT SELECT * FROM source",
        ] {
            let count: i64 = db
                .query_row(
                    &format!("SELECT count(*) FROM (SELECT * FROM {order})"),
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(count, 0, "{file_format:?}");
        }
    }
}

#[test]
fn malformed_import_rolls_back_and_spreadsheet_safety_is_explicit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("input.sqlite");
    let csv = dir.path().join("import.csv");
    let target = dir.path().join("export.tsv");
    let db = fixture(
        &path,
        "CREATE TABLE items (id INTEGER PRIMARY KEY, title TEXT)",
    );
    std::fs::write(&csv, "id,title\n1,first\n1,duplicate\n").unwrap();
    let worker = worker(&path);
    let jobs = TaskRegistry::default();
    let import = |conflict| ToolRequest::ImportRecords {
        table: "items".into(),
        columns: Vec::new(),
        conflict,
        options: format(RecordFormat::Csv),
        path: csv.clone(),
        preview: false,
    };
    let result = run(&worker, &jobs, import(Conflict::Abort));
    assert_eq!(result.status, Status::Failed);
    assert_eq!(result.error.unwrap().row, Some(3));
    assert_eq!(
        db.query_row("SELECT count(*) FROM items", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        0
    );
    let imported = done(run(&worker, &jobs, import(Conflict::Ignore)));
    assert_eq!(imported.rows, 1);
    assert_eq!(imported.skipped, 1);
    db.execute("UPDATE items SET title = '=TEST()'", [])
        .unwrap();

    let mut options = format(RecordFormat::Tsv);
    options.spreadsheet_safe = true;
    done(run(
        &worker,
        &jobs,
        ToolRequest::ExportTable {
            table: table("items"),
            columns: vec![1],
            options,
            path: target.clone(),
        },
    ));
    assert_eq!(
        std::fs::read_to_string(target).unwrap(),
        "\"title\"\r\n\"'=TEST()\"\r\n"
    );
}

#[test]
fn dump_restores_trigger_dependencies_and_preserves_db_if_script_fails() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.sqlite");
    let target = dir.path().join("target.sqlite");
    let script = dir.path().join("dump.sql");
    let source_db = fixture(
        &source,
        "
        CREATE TABLE parent (id INTEGER PRIMARY KEY AUTOINCREMENT);
        INSERT INTO parent VALUES (12);
        CREATE TABLE child (id INTEGER REFERENCES parent);
        CREATE TABLE audit (log TEXT);
        CREATE TRIGGER log_insert AFTER INSERT ON child BEGIN
            INSERT INTO audit VALUES ('first; log'); INSERT INTO audit VALUES ('second; log');
        END;
        INSERT INTO child VALUES (12);
        CREATE VIEW child_view AS SELECT id FROM child;
        CREATE INDEX child_idx ON child(id);
    ",
    );
    let destination = fixture(&target, "");
    let source_worker = worker(&source);
    let dest_worker = worker(&target);
    let jobs = TaskRegistry::default();
    done(run(
        &source_worker,
        &jobs,
        ToolRequest::Dump {
            tables: Vec::new(),
            mode: DumpMode::All,
            path: script.clone(),
        },
    ));
    done(run(
        &dest_worker,
        &jobs,
        ToolRequest::ImportSql(script.clone()),
    ));
    for db in [&source_db, &destination] {
        assert_eq!(
            db.query_row("SELECT count(*) FROM audit", [], |row| row.get::<_, i64>(0))
                .unwrap(),
            2
        );
        assert_eq!(
            db.query_row("SELECT id FROM child_view", [], |row| row.get::<_, i64>(0))
                .unwrap(),
            12
        );
        assert_eq!(
            db.query_row(
                "SELECT seq FROM sqlite_sequence WHERE name='parent'",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
            12
        );
    }

    std::fs::write(
        &script,
        "UPDATE audit SET log='before';\nBEGIN;\nUPDATE audit SET log='after';\n",
    )
    .unwrap();
    let failed = run(&dest_worker, &jobs, ToolRequest::ImportSql(script));
    assert_eq!(failed.status, Status::Failed);
    assert_eq!(failed.error.unwrap().row, Some(2));
    assert_eq!(
        destination
            .query_row("SELECT log FROM audit LIMIT 1", [], |row| row
                .get::<_, String>(0))
            .unwrap(),
        "first; log"
    );
}

#[test]
fn online_wal_backup_restore_and_report() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("live.sqlite");
    let backup = dir.path().join("backup.sqlite");
    let source = fixture(
        &path,
        "PRAGMA journal_mode=WAL; CREATE TABLE a(id INTEGER); INSERT INTO a VALUES (42)",
    );
    let worker = worker(&path);
    let jobs = TaskRegistry::default();
    source
        .execute_batch("BEGIN; INSERT INTO a VALUES (99)")
        .unwrap();
    done(run(&worker, &jobs, ToolRequest::Backup(backup.clone())));
    source.execute_batch("ROLLBACK; UPDATE a SET id=1").unwrap();
    let check = Connection::open(&backup).unwrap();
    assert_eq!(
        check
            .query_row("SELECT sum(id) FROM a", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        42
    );

    let report = done(run(
        &worker,
        &jobs,
        ToolRequest::Maintenance(Maintenance::Statistics),
    ));
    assert!(
        report
            .details
            .iter()
            .any(|row| row == &["journal_mode", "wal"])
    );
    assert!(
        report
            .details
            .iter()
            .any(|row| row.first().is_some_and(|name| name == "a"))
    );

    let info = worker.open_table(table("a"), 1000).unwrap();
    done(run(&worker, &jobs, ToolRequest::Restore(backup)));
    assert!(worker.result_page(&info.id, 0, 1, 1000).is_err());
    assert_eq!(
        source
            .query_row("SELECT sum(id) FROM a", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        42
    );
}

#[test]
fn retained_query_export_keeps_positions_and_never_replays_the_sql() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("input.sqlite");
    let exported = dir.path().join("retained.jsonl");
    let db = fixture(
        &path,
        "CREATE TABLE a(v INTEGER); INSERT INTO a VALUES(9223372036854775807)",
    );
    let worker = worker(&path);
    let jobs = TaskRegistry::default();
    let job = worker
        .start("SELECT v AS same, X'FF' AS same FROM a".into(), 1000, true)
        .unwrap();
    let until = Instant::now() + Duration::from_secs(2);
    let result = loop {
        if let Some(result) = worker.poll(&job).unwrap().result {
            break result;
        }
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(2));
    };
    let retained = result.statements[0].full_result.as_ref().unwrap();
    db.execute_batch("DELETE FROM a").unwrap();
    let report = run(
        &worker,
        &jobs,
        ToolRequest::ExportResult {
            columns: vec![1, 0],
            session_id: retained.id.clone(),
            options: format(RecordFormat::JsonLines),
            path: exported.clone(),
        },
    );
    assert_eq!(done(report).rows, 1);
    let text = std::fs::read_to_string(exported).unwrap();
    let mut lines = text.lines();
    let header: serde_json::Value = serde_json::from_str(lines.next().unwrap()).unwrap();
    assert_eq!(header[0]["value"], "same");
    assert_eq!(header[1]["value"], "same");
    let row: serde_json::Value = serde_json::from_str(lines.next().unwrap()).unwrap();
    assert_eq!(row[0]["value"], "ff");
    assert_eq!(row[1]["value"], "9223372036854775807");
}

#[test]
fn imports_external_json_object_rows_and_rejects_duplicate_keys() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("input.sqlite");
    let data = dir.path().join("rows.json");
    let db = fixture(
        &path,
        "CREATE TABLE a(id INTEGER PRIMARY KEY, label TEXT, active INTEGER)",
    );
    let worker = worker(&path);
    let jobs = TaskRegistry::default();
    let request = |format_type| ToolRequest::ImportRecords {
        table: "a".into(),
        columns: Vec::new(),
        conflict: Conflict::Abort,
        options: format(format_type),
        path: data.clone(),
        preview: false,
    };
    std::fs::write(
        &data,
        r#"[{"label":"猫","active":true,"id":9223372036854775807}]"#,
    )
    .unwrap();
    assert_eq!(
        done(run(&worker, &jobs, request(RecordFormat::Json))).rows,
        1
    );
    assert_eq!(
        db.query_row("SELECT id,label,active FROM a", [], |row| Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, i64>(2)?
        )))
        .unwrap(),
        (i64::MAX, "猫".to_owned(), 1)
    );
    std::fs::write(
        &data,
        "{\"id\":3,\"id\":4,\"label\":null,\"active\":false}\n",
    )
    .unwrap();
    assert_eq!(
        run(&worker, &jobs, request(RecordFormat::JsonLines)).status,
        Status::Failed
    );
    for number in ["-9223372036854775809", "18446744073709551616"] {
        std::fs::write(
            &data,
            format!(r#"[{{"id":{number},"label":null,"active":false}}]"#),
        )
        .unwrap();
        assert_eq!(
            run(&worker, &jobs, request(RecordFormat::Json)).status,
            Status::Failed
        );
    }
    assert_eq!(
        db.query_row("SELECT count(*) FROM a", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        1
    );
}

#[test]
fn data_only_dump_retains_the_destination_autoincrement_high_water_mark() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.sqlite");
    let target = dir.path().join("target.sqlite");
    let script = dir.path().join("dump.sql");
    let _source_db = fixture(
        &source,
        "
        CREATE TABLE sample(id INTEGER PRIMARY KEY AUTOINCREMENT);
        INSERT INTO sample VALUES (10);
    ",
    );
    let target_db = fixture(
        &target,
        "
        CREATE TABLE sample(id INTEGER PRIMARY KEY AUTOINCREMENT);
        INSERT INTO sample VALUES (100);
        DELETE FROM sample;
    ",
    );
    let source_worker = worker(&source);
    let target_worker = worker(&target);
    let jobs = TaskRegistry::default();
    done(run(
        &source_worker,
        &jobs,
        ToolRequest::Dump {
            tables: Vec::new(),
            mode: DumpMode::Data,
            path: script.clone(),
        },
    ));
    done(run(&target_worker, &jobs, ToolRequest::ImportSql(script)));
    target_db
        .execute("INSERT INTO sample DEFAULT VALUES", [])
        .unwrap();
    assert_eq!(target_db.last_insert_rowid(), 101);
}
