//! MySQL and MariaDB driver. A blocking connection owner drives a private Tokio runtime.

pub mod ddl;
pub mod edit;
mod schema;
pub mod schema_sync;
mod values;

use anandb_core::{
    BrowseRequest, ConnectionConfig, DatabaseCapabilities, DatabaseConnection, DatabaseError,
    DatabaseInfo, Dialect, ErrorKind, QueryCancellation, QueryRequest, QuerySink, SchemaObjectKind,
    SchemaSnapshot,
};
use mysql_async::{Conn, Opts, OptsBuilder, Params, QueryResult, SslOpts, prelude::*};
use std::{
    net::SocketAddr,
    ops::AsyncFnOnce,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{runtime::Runtime, sync::oneshot, time::timeout};

const MAX_PACKET_BYTES: usize = 8 * 1024 * 1024;
const MAX_RESULT_SETS: usize = 128;
const SERVICE_TIMEOUT: Duration = Duration::from_secs(30);

pub struct MySqlConnection {
    connection: Option<Conn>,
    runtime: Runtime,
    control_options: Opts,
    info: DatabaseInfo,
    server_version: (u16, u16, u16),
    active: Arc<Mutex<Option<oneshot::Sender<()>>>>,
}

impl MySqlConnection {
    pub fn open(config: &ConnectionConfig, password: Option<&str>) -> Result<Self, DatabaseError> {
        Self::open_at(config, password, None)
    }

    /// The dial override is an address owned by the application, such as an SSH forward.
    /// TLS still verifies the configured database hostname.
    pub fn open_at(
        config: &ConnectionConfig,
        password: Option<&str>,
        dial: Option<SocketAddr>,
    ) -> Result<Self, DatabaseError> {
        Self::open_with_roots(config, password, dial, Vec::new())
    }

    /// Extra trusted roots, for servers using private CAs. The caller supplies certificates,
    /// not paths that the SQL session or a database server controls.
    pub fn open_with_roots(
        config: &ConnectionConfig,
        password: Option<&str>,
        dial: Option<SocketAddr>,
        roots: Vec<Vec<u8>>,
    ) -> Result<Self, DatabaseError> {
        config.validate()?;
        if password.is_some_and(|value| value.len() > 4096 || value.contains('\0'))
            || roots.len() > 8
            || roots.iter().any(|root| root.len() > 64 * 1024)
            || (!config.tls && !roots.is_empty())
        {
            return Err(DatabaseError::invalid(
                "Invalid connection credentials or CA certificates",
            ));
        }
        let ssl = config.tls.then(|| {
            SslOpts::default().with_root_certs(roots.into_iter().map(Into::into).collect())
        });
        let builder = OptsBuilder::default()
            .ip_or_hostname(config.host.clone())
            .tcp_port(dial.map_or(config.port, |address| address.port()))
            .resolved_ips(dial.map(|address| vec![address.ip()]))
            .prefer_socket(false)
            .user(Some(config.username.as_str()))
            .pass(password)
            .ssl_opts(ssl)
            .max_allowed_packet(Some(MAX_PACKET_BYTES));

        // Do not install a LOCAL INFILE handler. The upstream default refuses local files.
        let options = builder.clone().db_name(Some(config.database.as_str()));
        let control_options = Opts::from(builder);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| {
                DatabaseError::new(ErrorKind::ConnectionFailed, "Database runtime unavailable")
            })?;
        let (connection, version, comment) = runtime.block_on(async {
            timeout(Duration::from_millis(config.connect_timeout_ms), async {
                let mut connection = Conn::new(options).await.map_err(connect_error)?;
                let (version, comment) = connection
                    .query_first::<mysql_async::Row, _>("SELECT VERSION(), @@version_comment")
                    .await
                    .map_err(connect_error)?
                    .and_then(|row| mysql_async::from_row_opt::<(String, String)>(row).ok())
                    .ok_or_else(|| {
                        DatabaseError::new(
                            ErrorKind::ConnectionFailed,
                            "Invalid server version metadata",
                        )
                    })?;
                connection
                    .query_drop("SET SESSION time_zone = '+00:00'")
                    .await
                    .map_err(connect_error)?;
                Ok((connection, version, comment))
            })
            .await
            .map_err(|_| DatabaseError::new(ErrorKind::TimedOut, "MySQL connection timed out"))?
        })?;
        let dialect = detect_dialect(&version, &comment);
        let server_version = connection.server_version();
        let capabilities = DatabaseCapabilities {
            query: true,
            browse: true,
            transactions: server_version >= (5, 0, 0),
            explain: true,
            editable_rows: true,
            schema_designer: true,
        };
        Ok(Self {
            connection: Some(connection),
            runtime,
            control_options,
            info: DatabaseInfo {
                dialect,
                version,
                database: config.database.clone(),
                capabilities,
            },
            server_version,
            active: Arc::default(),
        })
    }

    pub fn plan_ddl(&self, request: &ddl::DdlRequest) -> Result<ddl::DdlPlan, DatabaseError> {
        request.plan(self.info.dialect, self.server_version)
    }

    /// Executes one reviewed DDL statement on an independent session.
    pub fn apply_ddl(
        &mut self,
        request: ddl::DdlRequest,
        confirmed: bool,
    ) -> Result<ddl::DdlPlan, DatabaseError> {
        if !confirmed {
            return Err(DatabaseError::invalid(
                "Confirm that MySQL DDL can commit independently",
            ));
        }
        let plan = self.plan_ddl(&request)?;
        self.isolated(async |connection| {
            if let Some(kind) = plan.expected_kind {
                let actual =
                    schema::definition(connection, &request.namespace, kind, &request.name).await?;
                if actual.is_none() || actual != request.expected_definition {
                    return Err(DatabaseError::invalid(
                        "MySQL object definition changed since review",
                    )
                    .into());
                }
            }
            if matches!(request.change, ddl::DdlChange::ReplaceView { .. }) {
                let metadata: Option<(bool, String, String)> = connection.exec_first(
                    "SELECT BINARY DEFINER = CURRENT_USER(), CHARACTER_SET_CLIENT, COLLATION_CONNECTION
                     FROM information_schema.VIEWS WHERE BINARY TABLE_SCHEMA = ? AND BINARY TABLE_NAME = ?",
                    (&request.namespace, &request.name),
                ).await?;
                let Some((true, charset, collation)) = metadata else {
                    return Err(DatabaseError::invalid("Replacing a view requires its own definer account").into());
                };
                if charset != "utf8mb4" {
                    return Err(DatabaseError::invalid("Replacing this view requires preserving its client character set in the SQL editor").into());
                }
                connection.exec_drop("SET SESSION collation_connection = ?", (collation,)).await?;
            }
            if plan.prepare_required {
                connection
                    .query_drop(format!("USE {}", schema::identifier(&request.namespace)?))
                    .await?;
                // The server rejects scripts in PREPARE, including extra statements after AS SELECT.
                connection.exec_drop(&plan.sql, ()).await?;
            } else {
                connection.query_drop(&plan.sql).await?;
            }
            Ok(())
        })?;
        Ok(plan)
    }

    /// Applies grid changes in a private transaction independent of SQL editor state.
    pub fn apply_edits(
        &mut self,
        request: edit::EditRequest,
    ) -> Result<edit::EditSummary, DatabaseError> {
        request.validate()?;
        self.isolated(async move |connection| edit::apply(connection, request).await)
    }

    fn isolated<T, F>(&mut self, operation: F) -> Result<T, DatabaseError>
    where
        F: for<'a> AsyncFnOnce(&'a mut Conn) -> Result<T, OperationError>,
    {
        if self.connection.is_none() {
            return Err(disconnected());
        }
        let options = OptsBuilder::from_opts(self.control_options.clone()).client_found_rows(true);
        let result = self.runtime.block_on(async {
            let deadline = tokio::time::Instant::now() + SERVICE_TIMEOUT;
            let mut connection = timeout(SERVICE_TIMEOUT, Conn::new(options))
                .await
                .map_err(|_| {
                    DatabaseError::new(ErrorKind::TimedOut, "MySQL auxiliary connection timed out")
                })?
                .map_err(connect_error)?;
            let result = tokio::time::timeout_at(deadline, async {
                connection
                    .query_drop("SET SESSION sql_mode = 'STRICT_ALL_TABLES,NO_ENGINE_SUBSTITUTION'")
                    .await?;
                operation(&mut connection).await
            })
            .await;
            let _ = timeout(Duration::from_millis(100), connection.disconnect()).await;
            Ok(result)
        })?;
        match result {
            Ok(Ok(output)) => Ok(output),
            Ok(Err(OperationError::Server(error))) => Err(query_error(error)),
            Ok(Err(OperationError::Local(error) | OperationError::Application(error))) => {
                Err(error)
            }
            Ok(Err(OperationError::Interrupt(kind))) => {
                Err(DatabaseError::new(kind, "MySQL write interrupted"))
            }
            Err(_) => Err(DatabaseError::new(
                ErrorKind::TimedOut,
                "MySQL write timed out. Verify whether it committed before retrying.",
            )),
        }
    }

    fn run<T, F>(&mut self, duration: Duration, task: F) -> Result<T, DatabaseError>
    where
        F: for<'a> AsyncFnOnce(&'a mut Conn) -> Result<T, OperationError>,
    {
        let connection = self.connection.as_mut().ok_or_else(disconnected)?;
        let (sender, cancel) = oneshot::channel();
        *self.active.lock().map_err(|_| disconnected())? = Some(sender);
        let result = self.runtime.block_on(async {
            tokio::select! {
                biased;
                _ = cancel => Err(OperationError::Interrupt(ErrorKind::Cancelled)),
                result = timeout(duration, task(connection)) => match result {
                    Ok(result) => result,
                    Err(_) => Err(OperationError::Interrupt(ErrorKind::TimedOut)),
                }
            }
        });
        *self.active.lock().map_err(|_| disconnected())? = None;
        match result {
            Ok(output) => Ok(output),
            Err(OperationError::Server(error)) => {
                if error.is_fatal() {
                    self.close_connection(false);
                }
                Err(query_error(error))
            }
            Err(OperationError::Local(error)) => Err(error),
            Err(OperationError::Application(error)) => {
                // A rejected output may leave unread result sets. Retire the session.
                self.close_connection(true);
                Err(error)
            }
            Err(OperationError::Interrupt(kind)) => {
                self.close_connection(true);
                let message = match kind {
                    ErrorKind::Cancelled => {
                        "Query cancelled and session closed. Verify whether writes committed before interruption."
                    }
                    _ => {
                        "Query timed out and session closed. Verify whether writes committed before interruption."
                    }
                };
                Err(DatabaseError::new(kind, message))
            }
        }
    }

    fn close_connection(&mut self, interrupt: bool) {
        if let Some(connection) = self.connection.take() {
            self.runtime.block_on(async {
                if interrupt {
                    let id = connection.id();
                    let _ = timeout(Duration::from_secs(1), async {
                        let mut control = Conn::new(self.control_options.clone()).await?;
                        // A checked numeric connection ID from the active authenticated session.
                        control.query_drop(format!("KILL CONNECTION {id}")).await
                    })
                    .await;
                }
                let _ = timeout(Duration::from_millis(100), connection.disconnect()).await;
            });
        }
    }
}

impl Drop for MySqlConnection {
    fn drop(&mut self) {
        self.close_connection(false);
    }
}

struct Cancellation(Arc<Mutex<Option<oneshot::Sender<()>>>>);

impl QueryCancellation for Cancellation {
    fn cancel(&self) -> Result<(), DatabaseError> {
        if let Some(sender) = self.0.lock().map_err(|_| disconnected())?.take() {
            let _ = sender.send(());
        }
        Ok(())
    }
}

impl DatabaseConnection for MySqlConnection {
    fn info(&self) -> DatabaseInfo {
        self.info.clone()
    }

    fn cancellation(&self) -> Box<dyn QueryCancellation> {
        Box::new(Cancellation(Arc::clone(&self.active)))
    }

    fn query(
        &mut self,
        request: &QueryRequest,
        sink: &mut dyn QuerySink,
    ) -> Result<(), DatabaseError> {
        request.validate()?;
        // The server, using its current SQL mode, parses all statement boundaries.
        let sql = request.sql.clone();
        let script = request.script;
        self.run(
            Duration::from_millis(request.timeout_ms),
            async move |connection| {
                if script {
                    let result = connection.query_iter(sql).await?;
                    stream_results(result, sink).await
                } else {
                    let result = connection.exec_iter(sql, ()).await?;
                    stream_results(result, sink).await
                }
            },
        )
    }

    fn schema(&mut self) -> Result<SchemaSnapshot, DatabaseError> {
        let dialect = self.info.dialect;
        let version = self.server_version;
        self.run(SERVICE_TIMEOUT, async move |connection| {
            schema::read(connection, dialect, version).await
        })
    }

    fn browse(
        &mut self,
        request: &BrowseRequest,
        sink: &mut dyn QuerySink,
    ) -> Result<(), DatabaseError> {
        request.validate()?;
        let request = request.clone();
        self.run(SERVICE_TIMEOUT, async move |connection| {
            let table = schema::browse_statement(connection, &request).await?;
            let result = connection
                .exec_iter(table.sql, Params::Positional(table.parameters))
                .await?;
            stream_results(result, sink).await
        })
    }

    fn definition(
        &mut self,
        namespace: &str,
        kind: SchemaObjectKind,
        name: &str,
    ) -> Result<Option<String>, DatabaseError> {
        self.isolated(async |connection| {
            schema::definition(connection, namespace, kind, name).await
        })
    }

    fn is_closed(&self) -> bool {
        self.connection.is_none()
    }
}

async fn stream_results<P: Protocol>(
    mut result: QueryResult<'_, '_, P>,
    sink: &mut dyn QuerySink,
) -> Result<(), OperationError> {
    for _ in 0..MAX_RESULT_SETS {
        let columns = result.columns();
        let metadata = values::columns(columns.as_deref().unwrap_or_default())
            .map_err(OperationError::Application)?;
        let affected_rows = metadata.is_empty().then(|| result.affected_rows());
        sink.begin(metadata).map_err(OperationError::Application)?;
        while let Some(row) = result.next().await? {
            let columns = columns.as_deref().unwrap_or_default();
            let values = values::decode_row(row, columns).map_err(OperationError::Application)?;
            sink.row(values).map_err(OperationError::Application)?;
        }
        sink.finish(affected_rows)
            .map_err(OperationError::Application)?;
        if result.is_empty() && result.columns().is_none() {
            return Ok(());
        }
    }
    Err(OperationError::Application(DatabaseError::limit(
        "MySQL script exceeded its limit of 128 result sets",
    )))
}

fn detect_dialect(version: &str, comment: &str) -> Dialect {
    if version.to_ascii_lowercase().contains("mariadb")
        || comment.to_ascii_lowercase().contains("mariadb")
    {
        Dialect::MariaDb
    } else {
        Dialect::MySql
    }
}

fn disconnected() -> DatabaseError {
    DatabaseError::new(ErrorKind::Disconnected, "MySQL session is closed")
}

fn connect_error(error: mysql_async::Error) -> DatabaseError {
    let mut database_error = query_error(error);
    database_error.kind = ErrorKind::ConnectionFailed;
    database_error
}

fn query_error(error: mysql_async::Error) -> DatabaseError {
    match error {
        mysql_async::Error::Server(error) => {
            let mut database_error = DatabaseError::new(
                ErrorKind::QueryFailed,
                if error.code == 1419 {
                    "MySQL binary logging policy denied trigger or routine creation (1419)"
                        .to_owned()
                } else {
                    format!("MySQL server error {} ({})", error.code, error.state)
                },
            );
            database_error.sql_state = Some(error.state);
            database_error
        }
        mysql_async::Error::Io(mysql_async::IoError::Tls(_)) => DatabaseError::new(
            ErrorKind::Disconnected,
            "MySQL TLS negotiation or certificate validation failed",
        ),
        _ => DatabaseError::new(ErrorKind::Disconnected, "MySQL protocol or transport error"),
    }
}

enum OperationError {
    Server(mysql_async::Error),
    Local(DatabaseError),
    Application(DatabaseError),
    Interrupt(ErrorKind),
}

impl From<mysql_async::Error> for OperationError {
    fn from(value: mysql_async::Error) -> Self {
        Self::Server(value)
    }
}

impl From<DatabaseError> for OperationError {
    fn from(value: DatabaseError) -> Self {
        Self::Local(value)
    }
}
