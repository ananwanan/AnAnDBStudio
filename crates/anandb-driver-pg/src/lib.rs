//! PostgreSQL sessions, discovery, and typed result streaming.

pub mod ddl;
pub mod edit;
mod schema;
pub mod schema_sync;
mod values;

use std::future::Future;
use std::net::SocketAddr;
use std::time::Duration;

use anandb_core::{
    BrowseRequest, ConnectionConfig, DatabaseCapabilities, DatabaseConnection, DatabaseError,
    DatabaseInfo, DatabaseValue, Dialect, ErrorKind, MAX_CELL_BYTES, MAX_ROW_BYTES,
    QueryCancellation, QueryColumn, QueryRequest, QuerySink, SchemaObjectKind, SchemaSnapshot,
};
use futures_util::{TryStreamExt, pin_mut};
use postgres_native_tls::MakeTlsConnector;
use tokio::runtime::{Builder, Runtime};
use tokio::task::AbortHandle;
use tokio_postgres::config::SslMode;
use tokio_postgres::error::ErrorPosition;
use tokio_postgres::types::ToSql;
use tokio_postgres::{CancelToken, Client, Config, NoTls, SimpleQueryMessage};

const CANCELLATION_TIMEOUT: Duration = Duration::from_secs(4);

pub struct PostgresConnection {
    client: Client,
    config: Config,
    io: AbortHandle,
    runtime: Runtime,
    tls_connector: Option<MakeTlsConnector>,
    info: DatabaseInfo,
}

impl PostgresConnection {
    pub fn open(
        config: &ConnectionConfig,
        password: Option<&str>,
        route: Option<SocketAddr>,
    ) -> Result<Self, DatabaseError> {
        config.validate()?;
        if config.host.starts_with('/') {
            return Err(DatabaseError::invalid("Use a TCP host name for PostgreSQL"));
        }
        if route.is_some_and(|address| !address.ip().is_loopback()) {
            return Err(DatabaseError::invalid(
                "A tunnel must use a loopback address",
            ));
        }
        let timeout = Duration::from_millis(config.connect_timeout_ms);
        let mut pg = Config::new();
        pg.host(&config.host)
            .port(route.map_or(config.port, |address| address.port()))
            .dbname(&config.database)
            .user(&config.username)
            .application_name("AnAnDB Studio")
            .connect_timeout(timeout)
            .ssl_mode(if config.tls {
                SslMode::Require
            } else {
                SslMode::Disable
            });
        if let Some(route) = route {
            pg.hostaddr(route.ip());
        }
        if let Some(password) = password {
            pg.password(password);
        }
        let tls_connector = if config.tls {
            Some(MakeTlsConnector::new(
                native_tls::TlsConnector::new().map_err(|_| {
                    DatabaseError::new(
                        ErrorKind::ConnectionFailed,
                        "Unable to initialize system TLS",
                    )
                })?,
            ))
        } else {
            None
        };
        let runtime = runtime()?;
        let (client, io, version) = runtime.block_on(async {
            tokio::time::timeout(timeout, async {
                let (client, io) = open_transport(&pg, &tls_connector).await?;
                let version: String = client
                    .query_one("SHOW server_version", &[])
                    .await
                    .map_err(connect_error)?
                    .try_get(0)
                    .map_err(connect_error)?;
                Ok((client, io, version))
            })
            .await
            .map_err(|_| {
                DatabaseError::new(ErrorKind::TimedOut, "PostgreSQL connection timed out")
            })?
        })?;
        Ok(Self {
            client,
            config: pg,
            io,
            runtime,
            tls_connector,
            info: DatabaseInfo {
                dialect: Dialect::PostgreSql,
                version,
                database: config.database.clone(),
                capabilities: DatabaseCapabilities {
                    query: true,
                    browse: true,
                    transactions: true,
                    editable_rows: true,
                    schema_designer: true,
                    explain: true,
                },
            },
        })
    }
}

impl DatabaseConnection for PostgresConnection {
    fn info(&self) -> DatabaseInfo {
        self.info.clone()
    }

    fn cancellation(&self) -> Box<dyn QueryCancellation> {
        Box::new(PostgresCancellation {
            token: self.client.cancel_token(),
            tls: self.tls_connector.clone(),
        })
    }

    fn is_closed(&self) -> bool {
        self.io.is_finished() || self.client.is_closed()
    }

    fn query(
        &mut self,
        request: &QueryRequest,
        sink: &mut dyn QuerySink,
    ) -> Result<(), DatabaseError> {
        request.validate()?;
        self.with_deadline(request.timeout_ms, async {
            if request.script {
                run_script(&self.client, &request.sql, sink).await
            } else {
                run_typed(&self.client, &request.sql, &[], sink).await
            }
        })
    }

    fn schema(&mut self) -> Result<SchemaSnapshot, DatabaseError> {
        self.with_deadline(30_000, schema::discover(&self.client))
    }

    fn definition(
        &mut self,
        namespace: &str,
        kind: SchemaObjectKind,
        name: &str,
    ) -> Result<Option<String>, DatabaseError> {
        match kind {
            SchemaObjectKind::Table => self
                .with_isolated_session(async |client| {
                    edit::table_token(client, namespace, name).await
                })
                .map(Some),
            SchemaObjectKind::View => self.with_deadline(
                30_000,
                schema_sync::portable_view_definition(&self.client, namespace, name),
            ),
            _ => Ok(None),
        }
    }

    fn browse(
        &mut self,
        request: &BrowseRequest,
        sink: &mut dyn QuerySink,
    ) -> Result<(), DatabaseError> {
        request.validate()?;
        self.with_deadline(30_000, async {
            let (sql, value) = schema::browse_sql(&self.client, request).await?;
            let offset = request.offset as i64;
            let limit = i64::from(request.limit);
            let mut parameters: Vec<&(dyn ToSql + Sync)> = vec![&limit, &offset];
            if let Some(value) = &value {
                parameters.push(value);
            }
            run_typed(&self.client, &sql, &parameters, sink).await
        })
    }
}

impl PostgresConnection {
    pub fn apply_edits(
        &mut self,
        request: edit::EditRequest,
    ) -> Result<edit::EditSummary, DatabaseError> {
        self.with_isolated_session(async move |client| edit::apply(client, request).await)
    }

    pub fn plan_ddl(&mut self, request: &ddl::DdlRequest) -> Result<ddl::DdlPlan, DatabaseError> {
        self.with_isolated_session(async |client| ddl::plan(client, request).await)
    }

    pub fn apply_ddl(
        &mut self,
        request: &ddl::DdlRequest,
        reviewed: &ddl::DdlPlan,
        confirmed: bool,
    ) -> Result<ddl::DdlPlan, DatabaseError> {
        self.with_isolated_session(async |client| {
            ddl::apply(client, request, reviewed, confirmed).await
        })
    }

    fn with_isolated_session<T>(
        &self,
        operation: impl AsyncFnOnce(&mut Client) -> Result<T, DatabaseError>,
    ) -> Result<T, DatabaseError> {
        self.runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(35), async {
                let (mut client, io) = open_transport(&self.config, &self.tls_connector).await?;
                let _abort = AbortConnection(io);
                configure_mutation(&client).await?;
                operation(&mut client).await
            })
            .await
            .map_err(|_| {
                DatabaseError::new(
                    ErrorKind::TimedOut,
                    "PostgreSQL write request timed out. Verify whether the transaction committed.",
                )
            })?
        })
    }

    fn with_deadline<T>(
        &self,
        timeout_ms: u64,
        future: impl Future<Output = Result<T, DatabaseError>>,
    ) -> Result<T, DatabaseError> {
        self.runtime.block_on(async {
            match tokio::time::timeout(Duration::from_millis(timeout_ms), future).await {
                Ok(result) => result,
                Err(_) => {
                    self.io.abort();
                    // Drive the runtime until the transport task observes the abort.
                    tokio::task::yield_now().await;
                    Err(DatabaseError::new(
                        ErrorKind::TimedOut,
                        "PostgreSQL timed out. The session was closed; verify the outcome of any write.",
                    ))
                }
            }
        })
    }
}

struct AbortConnection(AbortHandle);

impl Drop for AbortConnection {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn open_transport(
    config: &Config,
    tls: &Option<MakeTlsConnector>,
) -> Result<(Client, AbortHandle), DatabaseError> {
    if let Some(tls) = tls.clone() {
        let (client, connection) = config.connect(tls).await.map_err(connect_error)?;
        let task = tokio::spawn(async move {
            let _ = connection.await;
        });
        Ok((client, task.abort_handle()))
    } else {
        let (client, connection) = config.connect(NoTls).await.map_err(connect_error)?;
        let task = tokio::spawn(async move {
            let _ = connection.await;
        });
        Ok((client, task.abort_handle()))
    }
}

async fn configure_mutation(client: &Client) -> Result<(), DatabaseError> {
    client
        .batch_execute(
            "SET statement_timeout = '25s'; SET lock_timeout = '5s'; SET search_path = pg_catalog;",
        )
        .await
        .map_err(query_error)
}

fn runtime() -> Result<Runtime, DatabaseError> {
    Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| {
            DatabaseError::new(
                ErrorKind::ConnectionFailed,
                "Unable to initialize PostgreSQL I/O",
            )
        })
}

struct PostgresCancellation {
    token: CancelToken,
    tls: Option<MakeTlsConnector>,
}

impl QueryCancellation for PostgresCancellation {
    fn cancel(&self) -> Result<(), DatabaseError> {
        runtime()?.block_on(async {
            tokio::time::timeout(CANCELLATION_TIMEOUT, async {
                match &self.tls {
                    Some(tls) => self.token.cancel_query(tls.clone()).await,
                    None => self.token.cancel_query(NoTls).await,
                }
            })
            .await
            .map_err(|_| {
                DatabaseError::new(ErrorKind::TimedOut, "PostgreSQL cancel request timed out")
            })?
            .map_err(query_error)
        })
    }
}

async fn run_typed(
    client: &Client,
    sql: &str,
    parameters: &[&(dyn ToSql + Sync)],
    sink: &mut dyn QuerySink,
) -> Result<(), DatabaseError> {
    let statement = client.prepare(sql).await.map_err(query_error)?;
    let columns = statement
        .columns()
        .iter()
        .map(|column| QueryColumn {
            name: column.name().to_owned(),
            type_name: column.type_().name().to_owned(),
        })
        .collect();
    sink.begin(columns)?;
    let rows = client
        .query_raw(&statement, parameters.iter().copied())
        .await
        .map_err(query_error)?;
    pin_mut!(rows);
    let mut capture_error = None;
    while let Some(row) = rows.as_mut().try_next().await.map_err(query_error)? {
        if capture_error.is_none() {
            capture_error = values::decode_row(&row)
                .and_then(|values| sink.row(values))
                .err();
        }
    }
    if let Some(error) = capture_error {
        return Err(error);
    }
    sink.finish(rows.rows_affected())
}

async fn run_script(
    client: &Client,
    sql: &str,
    sink: &mut dyn QuerySink,
) -> Result<(), DatabaseError> {
    let stream = client.simple_query_raw(sql).await.map_err(query_error)?;
    pin_mut!(stream);
    let mut started = false;
    let mut capture_error = None;
    while let Some(message) = stream.as_mut().try_next().await.map_err(query_error)? {
        if capture_error.is_some() {
            continue;
        }
        let item = match message {
            SimpleQueryMessage::RowDescription(columns) => {
                started = true;
                sink.begin(
                    columns
                        .iter()
                        .map(|column| QueryColumn {
                            name: column.name().to_owned(),
                            type_name: "postgres_text".into(),
                        })
                        .collect(),
                )
            }
            SimpleQueryMessage::Row(row) => {
                let mut bytes = 0;
                let values = (0..row.len())
                    .map(|index| {
                        let value = row.try_get(index).map_err(query_error)?;
                        let length = value.map_or(0, str::len);
                        bytes += length + 32;
                        if length > MAX_CELL_BYTES || bytes > MAX_ROW_BYTES {
                            return Err(DatabaseError::limit(
                                "PostgreSQL script row exceeds the capture limit",
                            ));
                        }
                        Ok(value.map_or(DatabaseValue::Null, |value| {
                            DatabaseValue::EngineText(value.to_owned())
                        }))
                    })
                    .collect::<Result<Vec<_>, _>>();
                values.and_then(|values| sink.row(values))
            }
            SimpleQueryMessage::CommandComplete(affected) => {
                let result = if started {
                    Ok(())
                } else {
                    sink.begin(Vec::new())
                };
                started = false;
                result.and_then(|()| sink.finish(Some(affected)))
            }
            _ => Ok(()),
        };
        capture_error = item.err();
    }
    capture_error.map_or(Ok(()), Err)
}

fn connect_error(error: tokio_postgres::Error) -> DatabaseError {
    let mut result = DatabaseError::new(
        ErrorKind::ConnectionFailed,
        "PostgreSQL could not connect. Check the address, credentials, and certificate trust.",
    );
    result.sql_state = error.code().map(|code| code.code().to_owned());
    result
}

pub(crate) fn query_error(error: tokio_postgres::Error) -> DatabaseError {
    if let Some(detail) = error.as_db_error() {
        let state = detail.code().code();
        let kind = if state == "57014" {
            ErrorKind::Cancelled
        } else {
            ErrorKind::QueryFailed
        };
        let mut result = DatabaseError::new(kind, detail.message());
        result.sql_state = Some(state.to_owned());
        result.position = match detail.position() {
            Some(ErrorPosition::Original(position)) => Some(*position),
            _ => None,
        };
        result
    } else if error.is_closed() {
        DatabaseError::new(ErrorKind::Disconnected, "PostgreSQL session disconnected")
    } else {
        DatabaseError::new(
            ErrorKind::QueryFailed,
            "PostgreSQL result could not be read",
        )
    }
}
