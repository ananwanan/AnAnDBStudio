use std::env;
use std::thread;
use std::time::{Duration, Instant};

use anandb_core::{
    BrowseFilter, BrowseRequest, ConnectionConfig, DatabaseConnection, DatabaseError,
    DatabaseValue, ErrorKind, QueryColumn, QueryRequest, QuerySink, SchemaObjectKind,
};
use anandb_driver_pg::PostgresConnection;

type CapturedStatement = (Vec<QueryColumn>, Vec<Vec<DatabaseValue>>, Option<u64>);

#[derive(Default)]
struct Capture {
    frames: Vec<CapturedStatement>,
}
impl QuerySink for Capture {
    fn begin(&mut self, columns: Vec<QueryColumn>) -> Result<(), DatabaseError> {
        self.frames.push((columns, Vec::new(), None));
        Ok(())
    }
    fn row(&mut self, values: Vec<DatabaseValue>) -> Result<(), DatabaseError> {
        self.frames.last_mut().unwrap().1.push(values);
        Ok(())
    }
    fn finish(&mut self, affected_rows: Option<u64>) -> Result<(), DatabaseError> {
        self.frames.last_mut().unwrap().2 = affected_rows;
        Ok(())
    }
}

fn config() -> Option<(ConnectionConfig, Option<String>)> {
    let host = env::var("ANANDB_TEST_PG_HOST").ok()?;
    let port = env::var("ANANDB_TEST_PG_PORT")
        .ok()
        .map(|value| value.parse().expect("numeric PostgreSQL test port"))
        .unwrap_or(5432);
    Some((
        ConnectionConfig {
            host,
            port,
            database: env::var("ANANDB_TEST_PG_DATABASE").expect("set ANANDB_TEST_PG_DATABASE"),
            username: env::var("ANANDB_TEST_PG_USER").expect("set ANANDB_TEST_PG_USER"),
            tls: false,
            connect_timeout_ms: 5000,
        },
        env::var("ANANDB_TEST_PG_PASSWORD").ok(),
    ))
}

fn run(
    connection: &mut PostgresConnection,
    sql: impl Into<String>,
    script: bool,
) -> Result<Capture, DatabaseError> {
    let mut capture = Capture::default();
    connection.query(
        &QueryRequest {
            sql: sql.into(),
            script,
            timeout_ms: 5000,
        },
        &mut capture,
    )?;
    Ok(capture)
}

#[test]
fn live_catalog_browsing_and_lossless_postgresql_results() {
    let Some((config, password)) = config() else {
        eprintln!("PostgreSQL integration skipped: fixture environment absent");
        return;
    };
    let mut connection = PostgresConnection::open(&config, password.as_deref(), None).unwrap();
    let namespace = format!("m7_{}", std::process::id());
    let script = format!(
        "
        CREATE SCHEMA {namespace};
        SET search_path TO {namespace},pg_catalog;
        CREATE TABLE parent (first_id bigint, second_id integer, PRIMARY KEY (first_id, second_id));
        INSERT INTO parent VALUES (9223372036854775807, 2);
        CREATE TABLE child (id bigint PRIMARY KEY, second_id integer, note text,
            FOREIGN KEY(id,second_id) REFERENCES parent(first_id,second_id));
        INSERT INTO child VALUES (9223372036854775807, 2, 'a;b');
        CREATE VIEW sample AS SELECT * FROM child;
        CREATE FUNCTION quoted() RETURNS text LANGUAGE sql AS $$ SELECT 'x;y'::text; $$;
        SELECT quoted();
    "
    );
    let frames = run(&mut connection, script, true).unwrap().frames;
    assert_eq!(frames.len(), 9);
    assert_eq!(
        frames.last().unwrap().1[0],
        vec![DatabaseValue::EngineText("x;y".into())]
    );

    let typed = run(&mut connection, "SELECT 9223372036854775807::bigint AS x, -123456789012345678901234567890.007700::numeric AS x, decode('ff0003','hex'), TIMESTAMPTZ '1999-12-31 23:59:59.999999+00', ARRAY[9223372036854775807::bigint,NULL], NULL::text", false).unwrap();
    let (columns, rows, _) = &typed.frames[0];
    assert_eq!(columns[0].name, columns[1].name);
    assert_eq!(rows[0][0], DatabaseValue::Integer(i64::MAX.to_string()));
    assert_eq!(
        rows[0][1],
        DatabaseValue::Decimal("-123456789012345678901234567890.007700".into())
    );
    assert_eq!(rows[0][2], DatabaseValue::Binary("ff0003".into()));
    assert_eq!(
        rows[0][3],
        DatabaseValue::EngineText("1999-12-31 23:59:59.999999+00:00".into())
    );
    assert!(
        matches!(&rows[0][4], DatabaseValue::EngineText(value) if value.contains("9223372036854775807"))
    );
    assert_eq!(rows[0][5], DatabaseValue::Null);
    let snapshot = connection.schema().unwrap();
    let parent = snapshot
        .objects
        .iter()
        .find(|object| {
            object.namespace == namespace
                && object.name == "parent"
                && object.kind == SchemaObjectKind::Table
        })
        .unwrap();
    assert_eq!(parent.columns[0].primary_key_position, Some(1));
    assert_eq!(parent.columns[1].primary_key_position, Some(2));
    let child = snapshot
        .objects
        .iter()
        .find(|object| object.namespace == namespace && object.name == "child")
        .unwrap();
    assert_eq!(
        child.foreign_keys[0].target_columns,
        ["first_id", "second_id"]
    );
    assert!(
        snapshot
            .objects
            .iter()
            .any(|object| object.kind == SchemaObjectKind::View && object.name == "sample")
    );

    let mut browse = Capture::default();
    connection
        .browse(
            &BrowseRequest {
                namespace: namespace.clone(),
                table: "child".into(),
                offset: 0,
                limit: 25,
                sort: None,
                filter: Some(BrowseFilter {
                    column: "note".into(),
                    value: Some("a;b".into()),
                }),
            },
            &mut browse,
        )
        .unwrap();
    assert_eq!(browse.frames[0].1.len(), 1);
    assert_eq!(browse.frames[0].1[0][2], DatabaseValue::Text("a;b".into()));

    run(
        &mut connection,
        "BEGIN; UPDATE child SET note = 'changed'; ROLLBACK;",
        true,
    )
    .unwrap();
    let check = run(&mut connection, "SELECT note FROM child", false).unwrap();
    assert_eq!(check.frames[0].1[0][0], DatabaseValue::Text("a;b".into()));
    run(
        &mut connection,
        format!("DROP SCHEMA {namespace} CASCADE"),
        false,
    )
    .unwrap();
}

#[test]
fn live_cancellation_and_deadline() {
    let Some((config, password)) = config() else {
        eprintln!("PostgreSQL integration skipped: fixture environment absent");
        return;
    };
    let mut connection = PostgresConnection::open(&config, password.as_deref(), None).unwrap();
    let token = connection.cancellation();
    let cancellation = thread::spawn(move || {
        thread::sleep(Duration::from_millis(250));
        token.cancel().unwrap();
    });
    let started = Instant::now();
    let error = run(&mut connection, "SELECT pg_sleep(8)", false)
        .err()
        .expect("query cancelled");
    cancellation.join().unwrap();
    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert!(started.elapsed() < Duration::from_secs(4));
    run(&mut connection, "SELECT 1", false).unwrap();
    let deadline = connection
        .query(
            &QueryRequest {
                sql: "SELECT pg_sleep(8)".into(),
                timeout_ms: 100,
                script: false,
            },
            &mut Capture::default(),
        )
        .unwrap_err();
    assert_eq!(deadline.kind, ErrorKind::TimedOut);
    assert!(connection.is_closed());
}

#[test]
fn live_primary_key_edits_conflict_and_preserve_manual_sql_transactions() {
    let Some((config, password)) = config() else {
        eprintln!("PostgreSQL integration skipped: fixture environment absent");
        return;
    };
    let mut connection = PostgresConnection::open(&config, password.as_deref(), None).unwrap();
    let mut other = PostgresConnection::open(&config, password.as_deref(), None).unwrap();
    let table = format!("m7_edit_{}", std::process::id());
    let target = format!("public.{table}");
    run(
        &mut connection,
        format!("CREATE TABLE {target}(id bigint PRIMARY KEY, note text)"),
        false,
    )
    .unwrap();
    run(
        &mut connection,
        format!("INSERT INTO {target} VALUES (9223372036854775807,'before')"),
        false,
    )
    .unwrap();
    let expected = connection
        .definition("public", SchemaObjectKind::Table, &table)
        .unwrap()
        .unwrap();
    let original = vec![
        DatabaseValue::Integer(i64::MAX.to_string()),
        DatabaseValue::Text("before".into()),
    ];
    let request = |value: &str| anandb_driver_pg::edit::EditRequest {
        namespace: "public".into(),
        table: table.clone(),
        expected_definition: expected.clone(),
        changes: vec![anandb_driver_pg::edit::RowChange::Update {
            original: original.clone(),
            values: [("note".into(), DatabaseValue::Text(value.into()))].into(),
        }],
    };
    run(&mut connection, "BEGIN", false).unwrap();
    run(
        &mut connection,
        "CREATE TEMP TABLE manual_transaction_test (id int)",
        false,
    )
    .unwrap();
    assert_eq!(connection.apply_edits(request("saved")).unwrap().updated, 1);
    let conflict = other.apply_edits(request("stale")).unwrap_err();
    assert!(conflict.message.contains("changed"));
    run(&mut connection, "ROLLBACK", false).unwrap();
    let result = run(&mut other, format!("SELECT note FROM {target}"), false).unwrap();
    assert_eq!(
        result.frames[0].1[0][0],
        DatabaseValue::Text("saved".into())
    );
    let temporary = run(
        &mut connection,
        "SELECT to_regclass('pg_temp.manual_transaction_test')",
        false,
    )
    .unwrap();
    assert_eq!(temporary.frames[0].1[0][0], DatabaseValue::Null);
    run(&mut connection, format!("DROP TABLE {target}"), false).unwrap();
}

#[test]
fn live_reviewed_postgresql_ddl_rejects_stale_and_multi_statement_plans() {
    use anandb_driver_pg::ddl::{Change, Column, ColumnType, DdlRequest};

    let Some((config, password)) = config() else {
        eprintln!("PostgreSQL integration skipped: fixture environment absent");
        return;
    };
    let mut db = PostgresConnection::open(&config, password.as_deref(), None).unwrap();
    let mut other = PostgresConnection::open(&config, password.as_deref(), None).unwrap();
    let namespace = format!("m7_ddl_{}", std::process::id());
    let named = |change| DdlRequest {
        namespace: namespace.clone(),
        change,
    };
    let create_schema = named(Change::CreateSchema);
    let preview = db.plan_ddl(&create_schema).unwrap();
    assert!(db.apply_ddl(&create_schema, &preview, false).is_err());
    db.apply_ddl(&create_schema, &preview, true).unwrap();
    let create_table = named(Change::CreateTable {
        table: "data\"row".into(),
        columns: vec![Column {
            name: "key".into(),
            column_type: ColumnType::Bigint,
            not_null: true,
        }],
        primary_key: vec!["key".into()],
    });
    let preview = db.plan_ddl(&create_table).unwrap();
    assert!(preview.sql.contains("\"data\"\"row\""));
    db.apply_ddl(&create_table, &preview, true).unwrap();
    let change_type = named(Change::AlterColumnType {
        table: "data\"row".into(),
        column: "key".into(),
        column_type: ColumnType::Numeric,
    });
    let preview = db.plan_ddl(&change_type).unwrap();
    assert!(
        preview
            .warnings
            .iter()
            .any(|warning| warning.contains("rewrite"))
    );
    db.apply_ddl(&change_type, &preview, true).unwrap();
    let create_view = named(Change::CreateView {
        name: "preview".into(),
        query: "SELECT 1 AS value".into(),
    });
    let preview = db.plan_ddl(&create_view).unwrap();
    db.apply_ddl(&create_view, &preview, true).unwrap();
    let replace_view = named(Change::ReplaceView {
        name: "preview".into(),
        query: "SELECT 2 AS value".into(),
    });
    let preview = db.plan_ddl(&replace_view).unwrap();
    db.apply_ddl(&replace_view, &preview, true).unwrap();
    let check = run(
        &mut other,
        format!("SELECT value FROM {namespace}.preview"),
        false,
    )
    .unwrap();
    assert_eq!(check.frames[0].1[0][0], DatabaseValue::Integer("2".into()));
    let drop_view = named(Change::DropView {
        name: "preview".into(),
    });
    let preview = db.plan_ddl(&drop_view).unwrap();
    db.apply_ddl(&drop_view, &preview, true).unwrap();
    let drop = named(Change::DropTable {
        table: "data\"row".into(),
    });
    let stale = db.plan_ddl(&drop).unwrap();
    run(
        &mut other,
        format!("ALTER TABLE {namespace}.\"data\"\"row\" ADD COLUMN note text"),
        false,
    )
    .unwrap();
    assert!(
        db.apply_ddl(&drop, &stale, true)
            .unwrap_err()
            .message
            .contains("changed")
    );
    let malicious_query = named(Change::CreateView {
        name: "check_view".into(),
        query: format!("SELECT 1; DROP TABLE {namespace}.\"data\"\"row\""),
    });
    let preview = db.plan_ddl(&malicious_query).unwrap();
    assert!(db.apply_ddl(&malicious_query, &preview, true).is_err());
    let current = db.plan_ddl(&drop).unwrap();
    assert!(current.destructive);
    db.apply_ddl(&drop, &current, true).unwrap();
    let drop_schema = named(Change::DropSchema);
    let current = db.plan_ddl(&drop_schema).unwrap();
    db.apply_ddl(&drop_schema, &current, true).unwrap();
}

#[test]
fn live_reconstructs_view_from_vendor_definition_only_on_a_known_search_path() {
    let Some((config, password)) = config() else {
        eprintln!("PostgreSQL integration skipped: fixture environment absent");
        return;
    };
    let mut connection = PostgresConnection::open(&config, password.as_deref(), None).unwrap();
    let namespace = format!("m9_sync_{}", std::process::id());
    run(
        &mut connection,
        format!(
            "CREATE SCHEMA {namespace}; SET search_path TO pg_catalog,{namespace};
         CREATE TABLE {namespace}.t(x INTEGER);
         INSERT INTO t(x) VALUES (7);
         CREATE VIEW {namespace}.v AS SELECT x AS \"select\" FROM t;
         CREATE VIEW {namespace}.barrier WITH (security_barrier=true) AS SELECT x FROM t;"
        ),
        true,
    )
    .unwrap();
    let body = connection
        .definition(&namespace, SchemaObjectKind::View, "v")
        .unwrap()
        .unwrap();
    assert!(
        connection
            .definition(&namespace, SchemaObjectKind::View, "barrier")
            .unwrap()
            .is_none()
    );
    let sql = anandb_driver_pg::schema_sync::create_view_preview(
        &namespace,
        "copied_view",
        &["select".to_owned()],
        &body,
    )
    .unwrap();
    run(&mut connection, sql, true).unwrap();
    let rows = run(
        &mut connection,
        format!("SELECT * FROM {namespace}.copied_view"),
        false,
    )
    .unwrap()
    .frames;
    assert_eq!(rows[0].1, vec![vec![DatabaseValue::Integer("7".into())]]);
    run(
        &mut connection,
        format!("SET search_path TO public; DROP SCHEMA {namespace} CASCADE;"),
        true,
    )
    .unwrap();
}

#[test]
fn live_tls_verifies_original_hostname_even_through_a_loopback_route() {
    let Some((mut config, password)) = config() else {
        eprintln!("PostgreSQL TLS integration skipped: fixture environment absent");
        return;
    };
    if env::var("ANANDB_TEST_PG_TLS").as_deref() != Ok("1") {
        eprintln!("PostgreSQL TLS integration skipped: fixture certificate absent");
        return;
    }
    let route = std::net::SocketAddr::from(([127, 0, 0, 1], config.port));
    config.tls = true;
    config.host = "localhost".into();
    let mut secure = PostgresConnection::open(&config, password.as_deref(), Some(route)).unwrap();
    let result = run(
        &mut secure,
        "SELECT ssl FROM pg_catalog.pg_stat_ssl WHERE pid = pg_catalog.pg_backend_pid()",
        false,
    )
    .unwrap();
    assert_eq!(result.frames[0].1[0][0], DatabaseValue::Boolean(true));
    config.host = "wrong-name.invalid".into();
    let error = PostgresConnection::open(&config, password.as_deref(), Some(route))
        .err()
        .expect("TLS name mismatch rejected");
    assert_eq!(error.kind, ErrorKind::ConnectionFailed);
}
