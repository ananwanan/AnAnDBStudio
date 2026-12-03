use std::{env, time::Duration};

use anandb_core::{
    BrowseFilter, BrowseRequest, BrowseSort, ConnectionConfig, DatabaseConnection, DatabaseError,
    DatabaseValue, Dialect, ErrorKind, QueryColumn, QueryRequest, QuerySink, SchemaObjectKind,
};
use anandb_driver_mysql::MySqlConnection;

#[derive(Default)]
struct Output(Vec<Set>);

struct Set {
    columns: Vec<QueryColumn>,
    rows: Vec<Vec<DatabaseValue>>,
    affected: Option<u64>,
}

impl QuerySink for Output {
    fn begin(&mut self, columns: Vec<QueryColumn>) -> Result<(), DatabaseError> {
        self.0.push(Set {
            columns,
            rows: Vec::new(),
            affected: None,
        });
        Ok(())
    }
    fn row(&mut self, values: Vec<DatabaseValue>) -> Result<(), DatabaseError> {
        self.0.last_mut().expect("result set").rows.push(values);
        Ok(())
    }
    fn finish(&mut self, affected_rows: Option<u64>) -> Result<(), DatabaseError> {
        self.0.last_mut().expect("result set").affected = affected_rows;
        Ok(())
    }
}

fn required(variable: &str) -> String {
    env::var(variable).unwrap_or_else(|_| panic!("Missing fixture variable {variable}"))
}

fn fixture() -> (MySqlConnection, String) {
    let config = ConnectionConfig {
        host: required("ANANDB_MYSQL_HOST"),
        port: env::var("ANANDB_MYSQL_PORT").map_or(3306, |value| value.parse().unwrap()),
        database: required("ANANDB_MYSQL_DATABASE"),
        username: required("ANANDB_MYSQL_USERNAME"),
        tls: env::var_os("ANANDB_MYSQL_CA").is_some(),
        connect_timeout_ms: 5000,
    };
    let roots = env::var_os("ANANDB_MYSQL_CA")
        .map(|path| std::fs::read(path).expect("fixture CA"))
        .into_iter()
        .collect();
    let engine = match required("ANANDB_MYSQL_EXPECT_DIALECT").as_str() {
        "mariadb" => Dialect::MariaDb,
        "mysql" => Dialect::MySql,
        _ => panic!("Use mariadb or mysql for ANANDB_MYSQL_EXPECT_DIALECT"),
    };
    let connection = MySqlConnection::open_with_roots(
        &config,
        Some(&required("ANANDB_MYSQL_PASSWORD")),
        None,
        roots,
    )
    .unwrap();
    assert_eq!(connection.info().dialect, engine);
    (connection, config.database)
}

fn query(connection: &mut MySqlConnection, sql: &str) -> Output {
    let mut sink = Output::default();
    connection
        .query(
            &QueryRequest {
                sql: sql.into(),
                timeout_ms: 10_000,
                script: true,
            },
            &mut sink,
        )
        .unwrap();
    sink
}

#[test]
#[ignore = "requires an authorized MySQL or MariaDB fixture"]
fn executes_scripts_and_browses_real_typed_records() {
    let (mut connection, namespace) = fixture();
    let suffix = std::process::id();
    let parent = format!("anandb_parent_{suffix}");
    let child = format!("anandb_child_{suffix}");
    let setup = format!("
        DROP TABLE IF EXISTS `{child}`, `{parent}`;
        CREATE TABLE `{parent}` (id INT PRIMARY KEY) ENGINE=InnoDB DEFAULT CHARACTER SET utf8mb4;
        CREATE TABLE `{child}` (
            id BIGINT UNSIGNED PRIMARY KEY,
            parent_id INT,
            magnitude DECIMAL(65,10),
            label VARCHAR(20),
            raw_value VARBINARY(32),
            day_zero DATE,
            clock_time TIME(3),
            active TINYINT(1),
            CONSTRAINT `anandb_fk_{suffix}` FOREIGN KEY (parent_id) REFERENCES `{parent}` (id)
        ) ENGINE=InnoDB DEFAULT CHARACTER SET utf8mb4;
        SET SESSION sql_mode = '';
        START TRANSACTION;
        INSERT INTO `{parent}` VALUES (1);
        INSERT INTO `{child}` VALUES
            (18446744073709551615,1,123456789012345678901234567890.1234567890,'é🦀',X'0001FF','0000-00-00','-100:00:05.350',1),
            (9,NULL,NULL,'',X'00',NULL,NULL,2);
        COMMIT;
        SELECT id AS duplicate_name, label AS duplicate_name FROM `{child}` ORDER BY id DESC;
    ");
    let setup_output = query(&mut connection, &setup);
    let last = setup_output.0.last().unwrap();
    assert_eq!(&last.affected, &None);
    assert_eq!(last.columns[0].name, "duplicate_name");
    assert_eq!(last.columns[1].name, "duplicate_name");
    assert_eq!(
        last.rows[0][0],
        DatabaseValue::UnsignedInteger(u64::MAX.to_string())
    );

    let snapshot = connection.schema().unwrap();
    assert!(snapshot.namespaces.contains(&namespace));
    let child_object = snapshot
        .objects
        .iter()
        .find(|value| value.name == child)
        .unwrap();
    assert_eq!(child_object.attributes["engine"], "InnoDB");
    assert!(child_object.attributes.contains_key("collation"));
    assert_eq!(child_object.foreign_keys[0].source_columns, ["parent_id"]);
    assert_eq!(child_object.foreign_keys[0].target_table, parent);
    assert_eq!(child_object.foreign_keys[0].target_columns, ["id"]);
    assert_eq!(child_object.columns[0].primary_key_position, Some(1));
    let ddl = connection
        .definition(&namespace, SchemaObjectKind::Table, &child)
        .unwrap()
        .unwrap();
    assert!(ddl.contains("ENGINE=InnoDB"));

    let mut page = Output::default();
    connection
        .browse(
            &BrowseRequest {
                namespace,
                table: child.clone(),
                offset: 0,
                limit: 1,
                sort: Some(BrowseSort {
                    column: "id".into(),
                    descending: true,
                }),
                filter: Some(BrowseFilter {
                    column: "id".into(),
                    value: Some(u64::MAX.to_string()),
                }),
            },
            &mut page,
        )
        .unwrap();
    let row = &page.0[0].rows[0];
    assert_eq!(
        row[2],
        DatabaseValue::Decimal("123456789012345678901234567890.1234567890".into())
    );
    assert_eq!(row[3], DatabaseValue::Text("é🦀".into()));
    assert_eq!(row[4], DatabaseValue::Binary("0001ff".into()));
    assert_eq!(row[5], DatabaseValue::EngineText("0000-00-00".into()));
    assert_eq!(row[6], DatabaseValue::EngineText("-100:00:05.350".into()));
    assert_eq!(row[7], DatabaseValue::Boolean(true));

    let output = query(
        &mut connection,
        &format!(
            "START TRANSACTION; DELETE FROM `{child}`; ROLLBACK; SELECT COUNT(*) FROM `{child}`;"
        ),
    );
    assert_eq!(output.0[1].affected, Some(2));
    assert!(
        matches!(output.0[3].rows[0][0], DatabaseValue::Integer(ref n) | DatabaseValue::UnsignedInteger(ref n) if n == "2")
    );
    query(
        &mut connection,
        &format!("DROP TABLE `{child}`, `{parent}`;"),
    );
}

#[test]
#[ignore = "requires an authorized MySQL or MariaDB fixture"]
fn cancels_and_retires_the_owning_session() {
    let (mut connection, _) = fixture();
    let cancel = connection.cancellation();
    let mut output = Output::default();
    let request = QueryRequest {
        sql: "SELECT SLEEP(30)".into(),
        timeout_ms: 4000,
        script: false,
    };
    let error = std::thread::scope(|scope| {
        scope.spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            cancel.cancel().unwrap();
        });
        connection.query(&request, &mut output).unwrap_err()
    });
    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert!(connection.is_closed());
    assert_eq!(
        connection.query(&request, &mut output).unwrap_err().kind,
        ErrorKind::Disconnected
    );
}

#[test]
#[ignore = "requires an authorized MySQL or MariaDB fixture"]
fn times_out_and_retires_the_owning_session() {
    let (mut connection, _) = fixture();
    let request = QueryRequest {
        sql: "SELECT SLEEP(30)".into(),
        timeout_ms: 200,
        script: false,
    };
    let mut output = Output::default();
    let error = connection.query(&request, &mut output).unwrap_err();
    assert_eq!(error.kind, ErrorKind::TimedOut);
    assert!(connection.is_closed());
}

#[test]
#[ignore = "requires an authorized MySQL or MariaDB fixture"]
fn grid_edits_are_atomic_and_detect_original_value_changes() {
    use anandb_driver_mysql::edit::{EditRequest, EditSummary, RowChange};
    use std::collections::BTreeMap;

    let (mut connection, namespace) = fixture();
    let table = format!("anandb_edits_{}", std::process::id());
    query(
        &mut connection,
        &format!(
            "DROP TABLE IF EXISTS `{table}`; CREATE TABLE `{table}` (id BIGINT UNSIGNED PRIMARY KEY, value VARCHAR(40)) ENGINE=InnoDB; INSERT INTO `{table}` VALUES (1, 'old');"
        ),
    );
    let expected_definition = connection
        .definition(&namespace, SchemaObjectKind::Table, &table)
        .unwrap()
        .unwrap();
    let request = |changes| EditRequest {
        namespace: namespace.clone(),
        table: table.clone(),
        expected_definition: expected_definition.clone(),
        changes,
    };
    let original = vec![
        DatabaseValue::UnsignedInteger("1".into()),
        DatabaseValue::Text("old".into()),
    ];
    let changes = |text: &str| BTreeMap::from([("value".into(), DatabaseValue::Text(text.into()))]);

    let result = connection
        .apply_edits(request(vec![RowChange::Update {
            original: original.clone(),
            values: changes("new"),
        }]))
        .unwrap();
    assert_eq!(
        result,
        EditSummary {
            inserted: 0,
            updated: 1,
            deleted: 0
        }
    );

    let insert = RowChange::Insert {
        values: BTreeMap::from([("id".into(), DatabaseValue::UnsignedInteger("2".into()))]),
    };
    let stale_delete = RowChange::Delete { original };
    let error = connection
        .apply_edits(request(vec![insert, stale_delete]))
        .unwrap_err();
    assert!(error.message.contains("row changed"));
    let output = query(&mut connection, &format!("SELECT value FROM `{table}`"));
    assert_eq!(
        output.0[0].rows,
        vec![vec![DatabaseValue::Text("new".into())]]
    );
    query(&mut connection, &format!("DROP TABLE `{table}`"));
}

#[test]
#[ignore = "requires an authorized MySQL or MariaDB fixture"]
fn ddl_preview_checks_definition_and_keeps_sql_editor_transaction_independent() {
    use anandb_driver_mysql::ddl::{
        ColumnDefinition, ColumnType, DdlChange, DdlRequest, DdlRisk, StorageEngine,
    };

    let (mut connection, namespace) = fixture();
    let table = format!("anandb_ddl_{}`x", std::process::id());
    let mut note_table = format!("anandb_ddl_notes_{}", std::process::id());
    note_table.make_ascii_lowercase();
    let create = DdlRequest {
        namespace: namespace.clone(),
        name: table.clone(),
        expected_definition: None,
        change: DdlChange::CreateTable {
            columns: vec![ColumnDefinition {
                name: "id".into(),
                data_type: ColumnType::BigInt { unsigned: true },
                nullable: false,
                auto_increment: true,
            }],
            primary_key: vec!["id".into()],
            engine: StorageEngine::InnoDb,
            charset: Some("utf8mb4".into()),
            collation: Some("utf8mb4_bin".into()),
        },
    };
    let preview = connection.plan_ddl(&create).unwrap();
    assert!(preview.implicitly_commits);
    assert_eq!(preview.risk, DdlRisk::DefinitionChange);
    assert!(
        preview
            .sql
            .contains("BIGINT UNSIGNED NOT NULL AUTO_INCREMENT")
    );
    assert!(preview.sql.contains("``x`"));

    query(
        &mut connection,
        &format!(
            "DROP TABLE IF EXISTS `{note_table}`; CREATE TABLE `{note_table}` (id INT) ENGINE=InnoDB; START TRANSACTION; INSERT INTO `{note_table}` VALUES (1);"
        ),
    );
    connection.apply_ddl(create, true).unwrap();
    query(&mut connection, "ROLLBACK");
    let count = query(
        &mut connection,
        &format!("SELECT COUNT(*) FROM `{note_table}`;"),
    );
    assert!(
        matches!(count.0[0].rows[0][0], DatabaseValue::Integer(ref n) | DatabaseValue::UnsignedInteger(ref n) if n == "0")
    );

    let request = |expected_definition| DdlRequest {
        namespace: namespace.clone(),
        name: table.clone(),
        expected_definition,
        change: DdlChange::DropTable,
    };
    assert_eq!(
        connection.plan_ddl(&request(None)).unwrap().risk,
        DdlRisk::DataLoss
    );
    assert!(connection.apply_ddl(request(None), false).is_err());
    assert!(
        connection
            .apply_ddl(request(Some("stale schema".into())), true)
            .is_err()
    );
    let definition = connection
        .definition(&namespace, SchemaObjectKind::Table, &table)
        .unwrap()
        .unwrap();
    connection
        .apply_ddl(request(Some(definition)), true)
        .unwrap();
    query(&mut connection, &format!("DROP TABLE `{note_table}`"));
}

#[test]
#[ignore = "requires an authorized MySQL or MariaDB fixture"]
fn reconstructs_ordinary_mysql_table_from_show_create() {
    let (mut connection, namespace) = fixture();
    let source = format!("anandb_sync_{}", std::process::id());
    query(
        &mut connection,
        &format!(
            "CREATE TABLE `{source}` (
        id BIGINT UNSIGNED PRIMARY KEY, name VARCHAR(32) DEFAULT 'a;b'
    ) ENGINE=InnoDB DEFAULT CHARACTER SET utf8mb4"
        ),
    );
    let definition = connection
        .definition(&namespace, SchemaObjectKind::Table, &source)
        .unwrap()
        .unwrap();
    let sql =
        anandb_driver_mysql::schema_sync::create_table_preview(&namespace, &source, &definition)
            .unwrap();
    query(&mut connection, &format!("DROP TABLE `{source}`"));
    query(&mut connection, &sql);
    let source_object = connection
        .schema()
        .unwrap()
        .objects
        .into_iter()
        .find(|table| {
            table.namespace == namespace
                && table.name == source
                && table.kind == SchemaObjectKind::Table
        })
        .unwrap();
    assert_eq!(source_object.columns[0].primary_key_position, Some(1));
    assert_eq!(source_object.attributes["engine"], "InnoDB");
    query(&mut connection, &format!("DROP TABLE `{source}`"));
}

#[test]
#[ignore = "requires an authorized MySQL or MariaDB fixture"]
fn creates_and_replaces_a_security_invoker_view_and_rejects_additional_statements() {
    use anandb_driver_mysql::ddl::{DdlChange, DdlRequest};

    let (mut connection, namespace) = fixture();
    let suffix = std::process::id();
    let table = format!("anandb_design_table_{suffix}");
    let view = format!("anandb_design_view_{suffix}");

    query(
        &mut connection,
        &format!(
            "DROP VIEW IF EXISTS `{view}`; DROP TABLE IF EXISTS `{table}`; CREATE TABLE `{table}` (id INT PRIMARY KEY, label VARCHAR(40)) ENGINE=InnoDB DEFAULT CHARACTER SET utf8mb4;"
        ),
    );
    let view_change = |sql: String| DdlRequest {
        namespace: namespace.clone(),
        name: view.clone(),
        expected_definition: None,
        change: DdlChange::CreateView { select_sql: sql },
    };
    assert!(
        connection
            .apply_ddl(view_change("SELECT 1; SELECT 2".into()), true)
            .is_err()
    );
    connection
        .apply_ddl(
            view_change(format!(
                "SELECT label FROM `{table}` WHERE id >= 1 WITH LOCAL CHECK OPTION"
            )),
            true,
        )
        .unwrap();
    let view_ddl = connection
        .definition(&namespace, SchemaObjectKind::View, &view)
        .unwrap()
        .unwrap();
    assert!(view_ddl.contains("SQL SECURITY INVOKER"));
    let output = query(
        &mut connection,
        &format!("INSERT INTO `{table}` VALUES (1, '用户'); SELECT label FROM `{view}`;"),
    );
    assert_eq!(output.0[1].rows[0][0], DatabaseValue::Text("用户".into()));
    let replace = DdlRequest {
        namespace: namespace.clone(),
        name: view.clone(),
        expected_definition: Some(view_ddl),
        change: DdlChange::ReplaceView {
            select_sql: format!("SELECT label FROM `{table}` WHERE id >= 2"),
        },
    };
    let plan = connection.plan_ddl(&replace).unwrap();
    assert!(plan.sql.contains("SQL SECURITY INVOKER"));
    assert!(plan.sql.contains("WITH LOCAL CHECK OPTION"));
    connection.apply_ddl(replace, true).unwrap();
    let replaced = query(
        &mut connection,
        &format!(
            "INSERT INTO `{table}` VALUES (2, '更新'); SELECT label FROM `{view}` ORDER BY label;",
        ),
    );
    assert_eq!(
        replaced.0[1].rows,
        vec![vec![DatabaseValue::Text("更新".into())]]
    );
    query(
        &mut connection,
        &format!("DROP VIEW `{view}`; DROP TABLE `{table}`;"),
    );
}
