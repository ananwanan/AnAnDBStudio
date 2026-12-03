use std::env;
use std::thread;
use std::time::{Duration, Instant};

use anandb_core::{
    BrowseFilter, BrowseRequest, ConnectionConfig, DatabaseConnection, DatabaseError,
    DatabaseValue, ErrorKind, QueryColumn, QueryRequest, QuerySink, SchemaObjectKind,
};
use anandb_driver_pg::PostgresConnection;

#[derive(Default)]
struct Capture {
    frames: Vec<(Vec<QueryColumn>, Vec<Vec<DatabaseValue>>, Option<u64>)>,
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
