//! Formats retained results without holding the full result in memory.

use std::io::{self, Write};

use anandb_core::{DatabaseError, DatabaseValue, ErrorKind};
use serde::{Deserialize, Serialize};

use crate::{ResultPage, ResultSummary};

const MAX_OUTPUT_BYTES: usize = 256 * 1024 * 1024;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExportFormat {
    Csv,
    Tsv,
    Json,
    JsonLines,
}

impl ExportFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Tsv => "tsv",
            Self::Json => "json",
            Self::JsonLines => "jsonl",
        }
    }

    fn delimiter(self) -> Option<u8> {
        match self {
            Self::Csv => Some(b','),
            Self::Tsv => Some(b'\t'),
            Self::Json | Self::JsonLines => None,
        }
    }
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum JsonRecord<'a> {
    Columns {
        columns: &'a [anandb_core::QueryColumn],
    },
    Row {
        values: &'a [DatabaseValue],
    },
}

pub(crate) fn write_result(
    output: &mut impl Write,
    format: ExportFormat,
    spreadsheet_safe: bool,
    result: &ResultSummary,
    mut read_page: impl FnMut(usize) -> Result<ResultPage, DatabaseError>,
) -> Result<usize, DatabaseError> {
    let mut output = OutputLimit { output, bytes: 0 };
    let delimiter = format.delimiter();
    if let Some(delimiter) = delimiter {
        for (index, column) in result.columns.iter().enumerate() {
            write_separator(&mut output, index, delimiter).map_err(write_error)?;
            write_text_field(&mut output, &column.name, spreadsheet_safe, false)
                .map_err(write_error)?;
        }
        output.write_all(b"\r\n").map_err(write_error)?;
    } else {
        if matches!(format, ExportFormat::Json) {
            output.write_all(b"[\n").map_err(write_error)?;
        }
        serde_json::to_writer(
            &mut output,
            &JsonRecord::Columns {
                columns: &result.columns,
            },
        )
        .map_err(write_error)?;
        if matches!(format, ExportFormat::JsonLines) {
            output.write_all(b"\n").map_err(write_error)?;
        }
    }

    let mut offset = 0;
    while offset < result.total_rows {
        let page = read_page(offset)?;
        let end = offset + page.rows.len();
        if page.rows.is_empty()
            || end > result.total_rows
            || page.next_offset != (end < result.total_rows).then_some(end)
        {
            return Err(DatabaseError::new(
                ErrorKind::QueryFailed,
                "Export result paging changed",
            ));
        }
        for row in &page.rows {
            if row.len() != result.columns.len() {
                return Err(DatabaseError::new(
                    ErrorKind::QueryFailed,
                    "Export row shape changed",
                ));
            }
            if let Some(delimiter) = delimiter {
                write_delimited_row(&mut output, row, delimiter, spreadsheet_safe)
                    .map_err(write_error)?;
            } else {
                if matches!(format, ExportFormat::Json) {
                    output.write_all(b",\n").map_err(write_error)?;
                }
                serde_json::to_writer(&mut output, &JsonRecord::Row { values: row })
                    .map_err(write_error)?;
                if matches!(format, ExportFormat::JsonLines) {
                    output.write_all(b"\n").map_err(write_error)?;
                }
            }
        }
        offset = end;
    }

    if matches!(format, ExportFormat::Json) {
        output.write_all(b"\n]\n").map_err(write_error)?;
    }
    output.flush().map_err(write_error)?;
    Ok(offset)
}

fn write_delimited_row(
    output: &mut impl Write,
    row: &[DatabaseValue],
    delimiter: u8,
    spreadsheet_safe: bool,
) -> io::Result<()> {
    for (index, value) in row.iter().enumerate() {
        write_separator(output, index, delimiter)?;
        match value {
            DatabaseValue::Null => output.write_all(br"\N")?,
            DatabaseValue::Boolean(value) => {
                output.write_all(if *value { b"true" } else { b"false" })?
            }
            DatabaseValue::Integer(value)
            | DatabaseValue::UnsignedInteger(value)
            | DatabaseValue::Decimal(value)
            | DatabaseValue::Real(value) => write_text_field(output, value, false, false)?,
            DatabaseValue::Binary(value) => {
                output.write_all(br"\B")?;
                output.write_all(value.as_bytes())?;
            }
            DatabaseValue::Opaque(value) => {
                output.write_all(br"\O")?;
                output.write_all(value.as_bytes())?;
            }
            DatabaseValue::Text(value) | DatabaseValue::EngineText(value) => {
                write_text_field(output, value, spreadsheet_safe, true)?;
            }
        }
    }
    output.write_all(b"\r\n")
}

fn write_separator(output: &mut impl Write, index: usize, delimiter: u8) -> io::Result<()> {
    if index != 0 {
        output.write_all(&[delimiter])?;
    }
    Ok(())
}

fn write_text_field(
    output: &mut impl Write,
    value: &str,
    spreadsheet_safe: bool,
    escape_marker_prefix: bool,
) -> io::Result<()> {
    output.write_all(b"\"")?;
    let formula_risk = value.trim_start().starts_with(['=', '+', '-', '@'])
        || value.starts_with(['\t', '\r', '\n']);
    if spreadsheet_safe && formula_risk {
        output.write_all(b"'")?;
    }
    if escape_marker_prefix && value.starts_with('\\') {
        output.write_all(br"\")?;
    }
    for (index, part) in value.split('"').enumerate() {
        if index != 0 {
            output.write_all(b"\"\"")?;
        }
        output.write_all(part.as_bytes())?;
    }
    output.write_all(b"\"")
}

struct OutputLimit<'a, W> {
    output: &'a mut W,
    bytes: usize,
}

impl<W: Write> Write for OutputLimit<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_OUTPUT_BYTES - self.bytes {
            return Err(io::Error::other("result export exceeded size limit"));
        }
        let written = self.output.write(bytes)?;
        self.bytes += written;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.output.flush()
    }
}

fn write_error(_: impl std::fmt::Display) -> DatabaseError {
    DatabaseError::new(
        ErrorKind::QueryFailed,
        "Unable to write result or export exceeds 256 MiB",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::QueryCapture;
    use anandb_core::{QueryColumn, QuerySink};
    use serde_json::{Value, json};

    fn export(format: ExportFormat, spreadsheet_safe: bool) -> String {
        let columns = [
            "same", "same", "decimal", "payload", "formula", "marker", "empty",
        ]
        .into_iter()
        .map(|name| QueryColumn {
            name: name.into(),
            type_name: "fixture".into(),
        })
        .collect();
        let mut capture = QueryCapture::new().unwrap();
        capture.begin(columns).unwrap();
        let row = vec![
            DatabaseValue::UnsignedInteger(u64::MAX.to_string()),
            DatabaseValue::Null,
            DatabaseValue::Decimal("-99999999999999999999999999999999999.0001".into()),
            DatabaseValue::Binary("00ff10".into()),
            DatabaseValue::Text(" =x(\"你好\")\nsecond".into()),
            DatabaseValue::Text(r"\N".into()),
            DatabaseValue::Text(String::new()),
        ];
        for _ in 0..2 {
            capture.row(row.clone()).unwrap();
        }
        capture.finish(None).unwrap();
        let summary = capture.summaries().remove(0);
        let mut output = Vec::new();
        assert_eq!(
            write_result(&mut output, format, spreadsheet_safe, &summary, |offset| {
                capture.page(0, offset, 1)
            })
            .unwrap(),
            2
        );
        String::from_utf8(output).unwrap()
    }

    #[test]
    fn tagged_json_preserves_positions_and_types() {
        let array: Vec<Value> = serde_json::from_str(&export(ExportFormat::Json, true)).unwrap();
        let lines: Vec<Value> = export(ExportFormat::JsonLines, false)
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(array, lines);
        assert_eq!(array.len(), 3);
        assert_eq!(array[0]["columns"][0]["name"], "same");
        assert_eq!(array[0]["columns"][1]["name"], "same");
        assert_eq!(
            array[1]["values"][0],
            json!({"type":"unsignedInteger","value":u64::MAX.to_string()})
        );
        assert_eq!(array[1]["values"][1], json!({"type":"null"}));
        assert_eq!(
            array[1]["values"][2]["value"],
            "-99999999999999999999999999999999999.0001"
        );
        assert_eq!(
            array[1]["values"][3],
            json!({"type":"binary","value":"00ff10"})
        );
    }

    #[test]
    fn delimited_formats_escape_quotes_formula_cells_and_null_markers() {
        let csv = export(ExportFormat::Csv, true);
        let tsv = export(ExportFormat::Tsv, false);
        assert!(csv.starts_with("\"same\",\"same\",\"decimal\""));
        assert!(tsv.starts_with("\"same\"\t\"same\"\t\"decimal\""));
        assert!(csv.contains(r#"\N,"-99999999999999999999999999999999999.0001",\B00ff10"#));
        assert!(csv.contains("' =x(\"\"你好\"\")\nsecond"));
        assert!(!tsv.contains("' =x"));
        assert!(csv.contains(r#","\\N","""#));
    }
}
