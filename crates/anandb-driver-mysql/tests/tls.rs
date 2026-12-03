use std::{env, net::SocketAddr};

use anandb_core::{ConnectionConfig, DatabaseConnection, Dialect, ErrorKind};
use anandb_driver_mysql::MySqlConnection;

fn fixture_variable(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("Missing TLS fixture variable {name}"))
}

#[test]
#[ignore = "requires a TLS database fixture with a private CA"]
fn verifies_the_database_hostname_across_a_dial_override() {
    let route: SocketAddr = fixture_variable("ANANDB_MYSQL_TLS_ROUTE").parse().unwrap();
    let mut config = ConnectionConfig {
        host: fixture_variable("ANANDB_MYSQL_TLS_HOST"),
        port: route.port(),
        database: fixture_variable("ANANDB_MYSQL_DATABASE"),
        username: fixture_variable("ANANDB_MYSQL_USERNAME"),
        tls: true,
        connect_timeout_ms: 3000,
    };
    let password = fixture_variable("ANANDB_MYSQL_PASSWORD");
    let roots = vec![std::fs::read(fixture_variable("ANANDB_MYSQL_CA")).unwrap()];
    let connection =
        MySqlConnection::open_with_roots(&config, Some(&password), Some(route), roots.clone())
            .unwrap();
    assert!(matches!(
        connection.info().dialect,
        Dialect::MySql | Dialect::MariaDb
    ));
    drop(connection);

    let untrusted = MySqlConnection::open_at(&config, Some(&password), Some(route))
        .err()
        .expect("private CA required");
    assert_eq!(untrusted.kind, ErrorKind::ConnectionFailed);
    config.host = "mismatched-db.test".into();
    let wrong_hostname =
        MySqlConnection::open_with_roots(&config, Some(&password), Some(route), roots)
            .err()
            .expect("certificate hostname must match the configured database host");
    assert_eq!(wrong_hostname.kind, ErrorKind::ConnectionFailed);
}
