//! Driver contracts shared by remote engines and the desktop adapter.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

pub const MAX_SQL_BYTES: usize = 256 * 1024;
pub const MAX_CELL_BYTES: usize = 64 * 1024;
pub const MAX_ROW_BYTES: usize = 512 * 1024;
pub const MAX_PAGE_ROWS: u16 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dialect {
    #[serde(rename = "postgresql")]
    PostgreSql,
    #[serde(rename = "mysql")]
    MySql,
    #[serde(rename = "mariadb")]
    MariaDb,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConnectionConfig {
    pub host: String,
    pub port: u16,
    pub database: String,
    pub username: String,
    pub tls: bool,
    pub connect_timeout_ms: u64,
}

impl ConnectionConfig {
    pub fn validate(&self) -> Result<(), DatabaseError> {
        if self.host.is_empty()
            || self.host.len() > 253
            || self
                .host
                .chars()
                .any(|ch| ch.is_whitespace() || ch.is_control())
            || self.port == 0
            || !(100..=60_000).contains(&self.connect_timeout_ms)
            || [&self.database, &self.username]
                .into_iter()
                .any(|value| value.is_empty() || value.len() > 255 || value.contains('\0'))
        {
            return Err(DatabaseError::invalid(
                "Invalid database endpoint or login parameters",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseCapabilities {
    pub query: bool,
    pub browse: bool,
    pub transactions: bool,
    pub editable_rows: bool,
    pub schema_designer: bool,
    pub explain: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseInfo {
    pub dialect: Dialect,
    pub version: String,
    pub database: String,
    pub capabilities: DatabaseCapabilities,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase")]
pub enum DatabaseValue {
    Null,
    Boolean(bool),
    Integer(String),
    UnsignedInteger(String),
    Decimal(String),
    Real(String),
    Text(String),
    /// Hexadecimal binary data.
    Binary(String),
    /// Read-only text in the engine's own representation.
    EngineText(String),
    /// Read-only hexadecimal binary value in the engine's wire format.
    Opaque(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryColumn {
    pub name: String,
    pub type_name: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QueryRequest {
    pub sql: String,
    pub timeout_ms: u64,
    #[serde(default)]
    pub script: bool,
}

impl QueryRequest {
    pub fn validate(&self) -> Result<(), DatabaseError> {
        if self.sql.trim().is_empty()
            || self.sql.len() > MAX_SQL_BYTES
            || self.sql.contains('\0')
            || !(100..=300_000).contains(&self.timeout_ms)
        {
            return Err(DatabaseError::invalid(
                "Invalid SQL length or query timeout",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BrowseRequest {
    pub namespace: String,
    pub table: String,
    pub offset: u64,
    pub limit: u16,
    pub sort: Option<BrowseSort>,
    pub filter: Option<BrowseFilter>,
}

impl BrowseRequest {
    pub fn validate(&self) -> Result<(), DatabaseError> {
        if !(1..=MAX_PAGE_ROWS).contains(&self.limit)
            || self.offset > i64::MAX as u64
            || self
                .filter
                .as_ref()
                .and_then(|filter| filter.value.as_ref())
                .is_some_and(|value| value.len() > MAX_CELL_BYTES || value.contains('\0'))
        {
            return Err(DatabaseError::invalid(
                "Invalid table page range or filter value",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BrowseSort {
    pub column: String,
    pub descending: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BrowseFilter {
    pub column: String,
    /// Equality against a bound value, or IS NULL when absent.
    pub value: Option<String>,
}

pub trait QuerySink {
    fn begin(&mut self, columns: Vec<QueryColumn>) -> Result<(), DatabaseError>;
    fn row(&mut self, values: Vec<DatabaseValue>) -> Result<(), DatabaseError>;
    fn finish(&mut self, affected_rows: Option<u64>) -> Result<(), DatabaseError>;
}

pub trait QueryCancellation: Send + Sync {
    fn cancel(&self) -> Result<(), DatabaseError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SchemaObjectKind {
    Table,
    View,
    MaterializedView,
    Index,
    Sequence,
    Trigger,
    Function,
    Procedure,
    Enum,
    Domain,
    Constraint,
    Extension,
    Event,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaColumn {
    pub name: String,
    pub type_name: String,
    pub nullable: bool,
    pub primary_key_position: Option<u16>,
    pub default_sql: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ForeignKey {
    pub name: String,
    pub target_namespace: String,
    pub target_table: String,
    pub source_columns: Vec<String>,
    pub target_columns: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaObject {
    pub namespace: String,
    pub name: String,
    pub kind: SchemaObjectKind,
    pub definition: Option<String>,
    pub columns: Vec<SchemaColumn>,
    pub parent: Option<String>,
    pub foreign_keys: Vec<ForeignKey>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub attributes: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaSnapshot {
    pub namespaces: Vec<String>,
    pub objects: Vec<SchemaObject>,
}

pub trait DatabaseConnection: Send + std::any::Any {
    fn info(&self) -> DatabaseInfo;
    fn cancellation(&self) -> Box<dyn QueryCancellation>;
    fn query(
        &mut self,
        request: &QueryRequest,
        sink: &mut dyn QuerySink,
    ) -> Result<(), DatabaseError>;
    fn schema(&mut self) -> Result<SchemaSnapshot, DatabaseError>;
    fn browse(
        &mut self,
        request: &BrowseRequest,
        sink: &mut dyn QuerySink,
    ) -> Result<(), DatabaseError>;
    fn definition(
        &mut self,
        _namespace: &str,
        _kind: SchemaObjectKind,
        _name: &str,
    ) -> Result<Option<String>, DatabaseError> {
        Ok(None)
    }
    fn is_closed(&self) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    InvalidArgument,
    ConnectionFailed,
    Disconnected,
    Busy,
    QueryFailed,
    Cancelled,
    TimedOut,
    Limit,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseError {
    pub kind: ErrorKind,
    pub message: String,
    pub sql_state: Option<String>,
    /// One-based character position sent by the engine.
    pub position: Option<u32>,
}

impl DatabaseError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            sql_state: None,
            position: None,
        }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::InvalidArgument, message)
    }

    pub fn limit(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Limit, message)
    }
}

impl fmt::Display for DatabaseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for DatabaseError {}
