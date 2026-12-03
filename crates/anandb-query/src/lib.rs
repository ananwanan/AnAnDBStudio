//! Disk-backed, position-preserving result storage for remote database statements.

mod export;
pub mod worker;

pub use export::ExportFormat;

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};

use anandb_core::{DatabaseError, DatabaseValue, ErrorKind, MAX_PAGE_ROWS, QueryColumn, QuerySink};
use serde::Serialize;

const MAX_CAPTURE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_PAGE_BYTES: usize = 2 * 1024 * 1024;
const MAX_ROW_BYTES: usize = 512 * 1024;
const MAX_ROWS: usize = 250_000;
const MAX_SETS: usize = 32;
const MAX_COLUMNS: usize = 2048;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResultSummary {
    pub columns: Vec<QueryColumn>,
    pub total_rows: usize,
    pub affected_rows: Option<String>,
    pub complete: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResultPage {
    pub rows: Vec<Vec<DatabaseValue>>,
    pub next_offset: Option<usize>,
}

struct ResultSet {
    summary: ResultSummary,
    rows: Vec<(u64, usize)>,
}

pub struct QueryCapture {
    sets: Vec<ResultSet>,
    file: File,
    bytes: u64,
    rows: usize,
}

impl QueryCapture {
    pub fn new() -> Result<Self, DatabaseError> {
        Ok(Self {
            sets: Vec::new(),
            file: tempfile::tempfile().map_err(file_error)?,
            bytes: 0,
            rows: 0,
        })
    }

    pub fn summaries(&self) -> Vec<ResultSummary> {
        self.sets.iter().map(|set| set.summary.clone()).collect()
    }

    pub fn page(
        &mut self,
        set: usize,
        offset: usize,
        limit: u16,
    ) -> Result<ResultPage, DatabaseError> {
        if !(1..=MAX_PAGE_ROWS).contains(&limit) {
            return Err(DatabaseError::invalid("Invalid result page limit"));
        }
        let set = self
            .sets
            .get(set)
            .ok_or_else(|| DatabaseError::invalid("Unknown result statement"))?;
        if offset > set.rows.len() {
            return Err(DatabaseError::invalid("Unknown result row offset"));
        }
        let mut rows = Vec::new();
        let mut bytes = 0;
        for &(position, length) in set.rows[offset..].iter().take(usize::from(limit)) {
            if bytes + length > MAX_PAGE_BYTES {
                break;
            }
            self.file
                .seek(SeekFrom::Start(position))
                .map_err(file_error)?;
            let mut buffer = vec![0; length];
            self.file.read_exact(&mut buffer).map_err(file_error)?;
            rows.push(serde_json::from_slice(&buffer).map_err(file_error)?);
            bytes += length;
        }
        let end = offset + rows.len();
        Ok(ResultPage {
            rows,
            next_offset: (end < set.rows.len()).then_some(end),
        })
    }

    fn active(&mut self) -> Result<&mut ResultSet, DatabaseError> {
        self.sets
            .last_mut()
            .filter(|set| !set.summary.complete)
            .ok_or_else(|| {
                DatabaseError::new(ErrorKind::QueryFailed, "Driver returned an unframed result")
            })
    }
}

impl QuerySink for QueryCapture {
    fn begin(&mut self, columns: Vec<QueryColumn>) -> Result<(), DatabaseError> {
        if self.sets.len() >= MAX_SETS
            || columns.len() > MAX_COLUMNS
            || columns
                .iter()
                .map(|column| column.name.len() + column.type_name.len())
                .sum::<usize>()
                > MAX_ROW_BYTES
        {
            return Err(DatabaseError::limit(
                "Query result exceeds statement or column limits",
            ));
        }
        if self.sets.last().is_some_and(|set| !set.summary.complete) {
            return Err(DatabaseError::new(
                ErrorKind::QueryFailed,
                "Driver overlapped result frames",
            ));
        }
        self.sets.push(ResultSet {
            summary: ResultSummary {
                columns,
                total_rows: 0,
                affected_rows: None,
                complete: false,
            },
            rows: Vec::new(),
        });
        Ok(())
    }

    fn row(&mut self, values: Vec<DatabaseValue>) -> Result<(), DatabaseError> {
        if self.active()?.summary.columns.len() != values.len() {
            return Err(DatabaseError::new(
                ErrorKind::QueryFailed,
                "Driver returned a row with the wrong column count",
            ));
        }
        if self.rows == MAX_ROWS {
            return Err(DatabaseError::limit(
                "Query exceeded the captured row limit",
            ));
        }
        let mut frame = BoundedRow(Vec::new());
        serde_json::to_writer(&mut frame, &values)
            .map_err(|_| DatabaseError::limit("Query row exceeds the capture size limit"))?;
        let length = frame.0.len();
        let position = self.bytes;
        if position + length as u64 > MAX_CAPTURE_BYTES {
            return Err(DatabaseError::limit(
                "Query exceeded the result file size limit",
            ));
        }
        self.file.write_all(&frame.0).map_err(file_error)?;
        let set = self.active()?;
        set.rows.push((position, length));
        set.summary.total_rows += 1;
        self.bytes += length as u64;
        self.rows += 1;
        Ok(())
    }

    fn finish(&mut self, affected_rows: Option<u64>) -> Result<(), DatabaseError> {
        let set = self.active()?;
        set.summary.affected_rows = affected_rows.map(|rows| rows.to_string());
        set.summary.complete = true;
        Ok(())
    }
}

struct BoundedRow(Vec<u8>);

impl Write for BoundedRow {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.0.len() + bytes.len() > MAX_ROW_BYTES {
            return Err(std::io::Error::other("result row too large"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn file_error(_: impl std::fmt::Display) -> DatabaseError {
    DatabaseError::new(
        ErrorKind::QueryFailed,
        "Unable to access the temporary query result",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_statement_results_and_retains_duplicate_column_names() {
        let mut capture = QueryCapture::new().unwrap();
        let column = QueryColumn {
            name: "same".into(),
            type_name: "bigint".into(),
        };
        capture.begin(vec![column.clone(), column]).unwrap();
        let row = vec![
            DatabaseValue::Integer(i64::MAX.to_string()),
            DatabaseValue::Null,
        ];
        capture.row(row.clone()).unwrap();
        capture.row(row.clone()).unwrap();
        capture.finish(Some(u64::MAX)).unwrap();
        capture.begin(Vec::new()).unwrap();
        capture.finish(Some(0)).unwrap();
        let page = capture.page(0, 0, 1).unwrap();
        assert_eq!(page.rows, vec![row]);
        assert_eq!(page.next_offset, Some(1));
        assert_eq!(capture.page(0, 1, 1).unwrap().next_offset, None);
        assert_eq!(
            capture.summaries()[0].affected_rows,
            Some(u64::MAX.to_string())
        );
        assert_eq!(capture.summaries()[1].total_rows, 0);
    }

    #[test]
    fn rejects_oversized_rows_and_keeps_prior_capture() {
        let mut capture = QueryCapture::new().unwrap();
        capture
            .begin(vec![QueryColumn {
                name: "value".into(),
                type_name: "text".into(),
            }])
            .unwrap();
        capture.row(vec![DatabaseValue::Null]).unwrap();
        assert!(
            capture
                .row(vec![DatabaseValue::Text("x".repeat(MAX_ROW_BYTES))])
                .is_err()
        );
        assert_eq!(capture.page(0, 0, 10).unwrap().rows.len(), 1);
    }
}
