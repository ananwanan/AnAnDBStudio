use std::{
    collections::BTreeMap,
    fmt,
    io::{BufRead, Read, Write},
};

use csv_core::{ReadRecordResult, Reader, ReaderBuilder};
use rusqlite::types::{ToSqlOutput, ValueRef};
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{self, MapAccess, SeqAccess, Visitor},
};

use serde_json::value::RawValue;

use super::ToolError;

pub const MAX_RECORD_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_FIELDS: usize = 2048;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RecordFormat {
    Csv,
    Tsv,
    Json,
    JsonLines,
}

impl RecordFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Tsv => "tsv",
            Self::Json => "json",
            Self::JsonLines => "jsonl",
        }
    }

    fn delimited(self) -> bool {
        matches!(self, Self::Csv | Self::Tsv)
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Encoding {
    #[default]
    Utf8,
    Utf8Bom,
    Latin1,
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Quote {
    #[default]
    Double,
    Single,
}

impl Quote {
    fn byte(self) -> u8 {
        match self {
            Self::Double => b'"',
            Self::Single => b'\'',
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Escape {
    #[default]
    DoubleQuote,
    Backslash,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecordOptions {
    pub format: RecordFormat,
    #[serde(default)]
    pub encoding: Encoding,
    #[serde(default)]
    pub delimiter: Option<String>,
    #[serde(default = "default_null")]
    pub null_token: String,
    pub header: bool,
    #[serde(default)]
    pub spreadsheet_safe: bool,
    #[serde(default)]
    pub quote: Quote,
    #[serde(default)]
    pub escape: Escape,
}

fn default_null() -> String {
    r"\N".to_owned()
}

impl RecordOptions {
    fn delimiter(&self) -> Result<u8, ToolError> {
        if !self.format.delimited() && (self.delimiter.is_some() || self.encoding != Encoding::Utf8)
        {
            return Err(ToolError::invalid(
                "JSON requires UTF-8 and does not support delimiters",
            ));
        }
        match self.delimiter.as_ref().map(|value| value.as_bytes()) {
            None => Ok(if self.format == RecordFormat::Tsv {
                b'\t'
            } else {
                b','
            }),
            Some(&[value])
                if value.is_ascii_graphic() && !matches!(value, b'"' | b'\\') || value == b'\t' =>
            {
                Ok(value)
            }
            _ => Err(ToolError::invalid(
                "Use a single ASCII separator other than a double quote or backslash",
            )),
        }
    }

    fn validate(&self) -> Result<u8, ToolError> {
        let delimiter = self.delimiter()?;
        if delimiter == self.quote.byte() {
            return Err(ToolError::invalid(
                "The separator and quote character must differ",
            ));
        }
        if self.null_token.is_empty()
            || self.null_token.len() > 64
            || (self.null_token.starts_with(r"\B") || self.null_token.starts_with(r"\T"))
            || self.null_token.starts_with(r"\\")
            || self.null_token.chars().any(char::is_control)
            || (self.spreadsheet_safe && formula_risk(&self.null_token))
        {
            return Err(ToolError::invalid(
                "Choose a distinct, non-empty NULL token up to 64 UTF-8 bytes",
            ));
        }
        Ok(delimiter)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Conflict {
    #[default]
    Abort,
    Ignore,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub(super) enum Cell {
    Null,
    Text { value: String },
    Integer { value: String },
    Real { value: String },
    Blob { value: String },
    TextBytes { value: String },
}

impl Cell {
    pub(super) fn from_value(value: ValueRef<'_>) -> Self {
        match value {
            ValueRef::Null => Self::Null,
            ValueRef::Integer(value) => Self::Integer {
                value: value.to_string(),
            },
            ValueRef::Real(value) => Self::Real {
                value: value.to_string(),
            },
            ValueRef::Text(value) => match std::str::from_utf8(value) {
                Ok(value) => Self::Text {
                    value: value.to_owned(),
                },
                Err(_) => Self::TextBytes {
                    value: crate::query::hex(value),
                },
            },
            ValueRef::Blob(value) => Self::Blob {
                value: crate::query::hex(value),
            },
        }
    }

    fn as_delimited(&self, options: &RecordOptions) -> String {
        match self {
            Self::Null => options.null_token.clone(),
            Self::Integer { value } | Self::Real { value } => value.clone(),
            Self::Blob { value } => format!(r"\B{value}"),
            Self::TextBytes { value } => format!(r"\T{value}"),
            Self::Text { value } => {
                if value.starts_with('\\') || value == &options.null_token {
                    return format!(r"\{value}");
                }
                if options.spreadsheet_safe && formula_risk(value) {
                    return format!("'{value}");
                }
                value.clone()
            }
        }
    }

    fn from_delimited(value: String, options: &RecordOptions) -> Self {
        if value == options.null_token {
            return Self::Null;
        }
        if let Some(text) = value.strip_prefix('\\') {
            if text.starts_with('\\') || text == options.null_token {
                return Self::Text { value: text.into() };
            }
            if let Some(blob) = text.strip_prefix('B') {
                return Self::Blob { value: blob.into() };
            }
            if let Some(text_bytes) = text.strip_prefix('T') {
                return Self::TextBytes {
                    value: text_bytes.into(),
                };
            }
        }
        Self::Text { value }
    }

    pub(super) fn bind(&self) -> Result<ToSqlOutput<'_>, ToolError> {
        use rusqlite::types::Value;
        let invalid = || ToolError::invalid("Invalid typed field in input record");
        Ok(match self {
            Self::Null => ToSqlOutput::Owned(Value::Null),
            Self::Integer { value } => {
                ToSqlOutput::Owned(Value::Integer(value.parse().map_err(|_| invalid())?))
            }
            Self::Real { value } => {
                let number: f64 = value.parse().map_err(|_| invalid())?;
                if number.is_nan() {
                    return Err(invalid());
                }
                ToSqlOutput::Owned(Value::Real(number))
            }
            Self::Text { value } => ToSqlOutput::Borrowed(ValueRef::Text(value.as_bytes())),
            Self::Blob { value } | Self::TextBytes { value } => {
                ToSqlOutput::Owned(Value::Blob(unhex(value)?))
            }
        })
    }

    pub(super) fn sql_literal(&self, output: &mut impl Write) -> Result<(), ToolError> {
        match self {
            Self::Null => write!(output, "NULL")?,
            Self::Integer { value } => write!(output, "{value}")?,
            Self::Real { value } => match value.as_str() {
                "inf" => write!(output, "9.0e+999")?,
                "-inf" => write!(output, "-9.0e+999")?,
                _ if !value.contains(['.', 'e', 'E']) => write!(output, "{value}.0")?,
                _ => write!(output, "{value}")?,
            },
            Self::Blob { value } => write!(output, "X'{value}'")?,
            Self::TextBytes { value } => write!(output, "CAST(X'{value}' AS TEXT)")?,
            Self::Text { value } if value.contains('\0') => write!(
                output,
                "CAST(X'{}' AS TEXT)",
                crate::query::hex(value.as_bytes())
            )?,
            Self::Text { value } => write!(output, "'{}'", value.replace('\'', "''"))?,
        }
        Ok(())
    }
}

fn formula_risk(value: &str) -> bool {
    value.trim_start().starts_with(['=', '+', '-', '@']) || value.starts_with(['\t', '\r', '\n'])
}

fn unhex(value: &str) -> Result<Vec<u8>, ToolError> {
    let (pairs, remainder) = value.as_bytes().as_chunks::<2>();
    let invalid = || ToolError::invalid("Invalid hexadecimal field");
    if !remainder.is_empty() {
        return Err(invalid());
    }
    pairs
        .iter()
        .map(|[high, low]| {
            let high = (*high as char).to_digit(16).ok_or_else(invalid)?;
            let low = (*low as char).to_digit(16).ok_or_else(invalid)?;
            Ok((high * 16 + low) as u8)
        })
        .collect()
}

pub(super) struct RecordsWriter<'a, W> {
    output: W,
    options: &'a RecordOptions,
    delimiter: u8,
    first: bool,
}

impl<'a, W: Write> RecordsWriter<'a, W> {
    pub(super) fn new(mut output: W, options: &'a RecordOptions) -> Result<Self, ToolError> {
        let delimiter = options.validate()?;
        if options.encoding == Encoding::Utf8Bom {
            output.write_all(b"\xef\xbb\xbf")?;
        }
        if options.format == RecordFormat::Json {
            output.write_all(b"[\n")?;
        }
        Ok(Self {
            output,
            options,
            delimiter,
            first: true,
        })
    }

    pub(super) fn header(&mut self, columns: &[String]) -> Result<(), ToolError> {
        if self.options.header {
            self.record(columns.iter().cloned().map(|value| Cell::Text { value }))?;
        }
        Ok(())
    }

    pub(super) fn record(
        &mut self,
        fields: impl IntoIterator<Item = Cell>,
    ) -> Result<(), ToolError> {
        if self.options.format.delimited() {
            for (index, cell) in fields.into_iter().enumerate() {
                if index > 0 {
                    self.output.write_all(&[self.delimiter])?;
                }
                let quote = self.options.quote.byte();
                self.output.write_all(&[quote])?;
                let mut field = String::new();
                for ch in cell.as_delimited(self.options).chars() {
                    if self.options.escape == Escape::Backslash
                        && (ch == char::from(quote) || ch == '\\')
                    {
                        field.push('\\');
                    } else if ch == char::from(quote) {
                        field.push(ch);
                    }
                    field.push(ch);
                }
                if self.options.encoding == Encoding::Latin1 {
                    let encoded = field
                        .chars()
                        .map(|ch| {
                            u8::try_from(ch as u32).map_err(|_| {
                                ToolError::invalid("Value cannot be represented in Latin-1")
                            })
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    self.output.write_all(&encoded)?;
                } else {
                    self.output.write_all(field.as_bytes())?;
                }
                self.output.write_all(&[quote])?;
            }
            self.output.write_all(b"\r\n")?;
        } else {
            if !self.first {
                self.output
                    .write_all(if self.options.format == RecordFormat::Json {
                        b",\n"
                    } else {
                        b"\n"
                    })?;
            }
            let row: Vec<_> = fields.into_iter().collect();
            serde_json::to_writer(&mut self.output, &row)
                .map_err(|_| ToolError::invalid("Unable to write JSON row"))?;
        }
        self.first = false;
        Ok(())
    }

    pub(super) fn finish(mut self) -> Result<(), ToolError> {
        if self.options.format == RecordFormat::Json {
            self.output.write_all(b"\n]\n")?;
        } else if self.options.format == RecordFormat::JsonLines && !self.first {
            self.output.write_all(b"\n")?;
        }
        self.output.flush()?;
        Ok(())
    }
}

enum JsonMode {
    Positional,
    Named(Vec<String>),
}

enum JsonRow {
    Positional(Vec<Box<RawValue>>),
    Named(BTreeMap<String, Box<RawValue>>),
}

impl<'de> Deserialize<'de> for JsonRow {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct RowVisitor;

        impl<'de> Visitor<'de> for RowVisitor {
            type Value = JsonRow;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a JSON row as an array or an object with unique field names")
            }

            fn visit_seq<S: SeqAccess<'de>>(self, mut input: S) -> Result<JsonRow, S::Error> {
                let mut items = Vec::new();
                while let Some(item) = input.next_element()? {
                    if items.len() == MAX_FIELDS {
                        return Err(de::Error::custom("row has more than 2048 fields"));
                    }
                    items.push(item);
                }
                Ok(JsonRow::Positional(items))
            }

            fn visit_map<M: MapAccess<'de>>(self, mut input: M) -> Result<JsonRow, M::Error> {
                let mut items = BTreeMap::new();
                while let Some((key, value)) = input.next_entry()? {
                    if items.len() == MAX_FIELDS {
                        return Err(de::Error::custom("row has more than 2048 fields"));
                    }
                    if items.insert(key, value).is_some() {
                        return Err(de::Error::custom("duplicate object field name"));
                    }
                }
                Ok(JsonRow::Named(items))
            }
        }

        deserializer.deserialize_any(RowVisitor)
    }
}

fn json_cell(field: &RawValue) -> Result<Cell, ToolError> {
    let raw = field.get();
    let invalid = || ToolError::invalid("Invalid JSON field or out-of-range SQLite number");
    match raw.as_bytes().first() {
        Some(b'n') => Ok(Cell::Null),
        Some(b't') => Ok(Cell::Integer { value: "1".into() }),
        Some(b'f') => Ok(Cell::Integer { value: "0".into() }),
        Some(b'"') => serde_json::from_str(raw)
            .map(|value| Cell::Text { value })
            .map_err(|_| invalid()),
        Some(b'{') => serde_json::from_str(raw).map_err(|_| invalid()),
        Some(b'-' | b'0'..=b'9') => {
            if raw.contains(['.', 'e', 'E']) {
                let value: f64 = raw.parse().map_err(|_| invalid())?;
                if !value.is_finite() {
                    return Err(invalid());
                }
                Ok(Cell::Real {
                    value: value.to_string(),
                })
            } else {
                let value: i64 = raw.parse().map_err(|_| invalid())?;
                Ok(Cell::Integer {
                    value: value.to_string(),
                })
            }
        }
        _ => Err(invalid()),
    }
}

pub(super) struct RecordsReader<'a, R> {
    input: R,
    options: &'a RecordOptions,
    csv: Reader,
    record: Vec<u8>,
    ends: Vec<usize>,
    array_started: bool,
    array_finished: bool,
    json_mode: Option<JsonMode>,
    pending_json_row: Option<Vec<Cell>>,
    offset: u64,
}

impl<'a, R: BufRead> RecordsReader<'a, R> {
    pub(super) fn new(input: R, options: &'a RecordOptions) -> Result<Self, ToolError> {
        let delimiter = options.validate()?;
        Ok(Self {
            input,
            options,
            csv: ReaderBuilder::new()
                .delimiter(delimiter)
                .quote(options.quote.byte())
                .double_quote(options.escape == Escape::DoubleQuote)
                .escape((options.escape == Escape::Backslash).then_some(b'\\'))
                .build(),
            record: Vec::new(),
            ends: vec![0; MAX_FIELDS + 1],
            array_started: false,
            array_finished: false,
            json_mode: None,
            pending_json_row: None,
            offset: 0,
        })
    }

    pub(super) fn offset(&self) -> u64 {
        self.offset
    }

    pub(super) fn read(&mut self) -> Result<Option<Vec<Cell>>, ToolError> {
        match self.options.format {
            RecordFormat::Csv | RecordFormat::Tsv => self.read_csv(),
            RecordFormat::Json | RecordFormat::JsonLines => self.read_json(),
        }
    }

    fn read_csv(&mut self) -> Result<Option<Vec<Cell>>, ToolError> {
        self.record.resize(MAX_RECORD_BYTES, 0);
        let mut written = 0;
        let mut fields = 0;
        let start = self.offset;
        loop {
            let available = self.input.fill_buf()?;
            let (result, read, output, ends) = self.csv.read_record(
                available,
                &mut self.record[written..],
                &mut self.ends[fields..],
            );
            self.offset += read as u64;
            self.input.consume(read);
            if self.offset - start > (MAX_RECORD_BYTES * 2) as u64 {
                return Err(ToolError::invalid(
                    "Delimited input record exceeds the size limit",
                ));
            }
            written += output;
            fields += ends;
            match result {
                ReadRecordResult::InputEmpty => continue,
                ReadRecordResult::OutputFull | ReadRecordResult::OutputEndsFull => {
                    return Err(ToolError::invalid(
                        "Delimited input record exceeds 4 MiB or 2048 fields",
                    ));
                }
                ReadRecordResult::End => return Ok(None),
                ReadRecordResult::Record if fields > MAX_FIELDS => {
                    return Err(ToolError::invalid("Input record has more than 2048 fields"));
                }
                ReadRecordResult::Record => {
                    let mut begin = 0;
                    return self.ends[..fields]
                        .iter()
                        .map(|&end| {
                            let field = &self.record[begin..end];
                            begin = end;
                            let text = if self.options.encoding == Encoding::Latin1 {
                                field.iter().map(|&byte| char::from(byte)).collect()
                            } else {
                                std::str::from_utf8(field)
                                    .map_err(|_| {
                                        ToolError::invalid("Input record is not valid UTF-8")
                                    })?
                                    .to_owned()
                            };
                            Ok(Cell::from_delimited(text, self.options))
                        })
                        .collect::<Result<Vec<_>, _>>()
                        .map(Some);
                }
            }
        }
    }

    fn read_json(&mut self) -> Result<Option<Vec<Cell>>, ToolError> {
        if let Some(row) = self.pending_json_row.take() {
            return Ok(Some(row));
        }
        self.record.clear();
        if self.options.format == RecordFormat::JsonLines {
            let read = self
                .input
                .by_ref()
                .take((MAX_RECORD_BYTES + 1) as u64)
                .read_until(b'\n', &mut self.record)?;
            self.offset += read as u64;
            if read == 0 {
                return Ok(None);
            }
        } else if !self.frame_array_row()? {
            return Ok(None);
        }

        if self.record.len() > MAX_RECORD_BYTES {
            return Err(ToolError::invalid("JSON input record exceeds 4 MiB"));
        }
        let row: JsonRow = serde_json::from_slice(&self.record).map_err(|_| {
            ToolError::invalid("Invalid JSON row, duplicate object field, or field limit exceeded")
        })?;
        let invalid_mode = || {
            ToolError::invalid(
                "JSON records must consistently use arrays or objects with the same field names",
            )
        };
        match row {
            JsonRow::Positional(values) => {
                if matches!(self.json_mode, Some(JsonMode::Named(_))) {
                    return Err(invalid_mode());
                }
                self.json_mode = Some(JsonMode::Positional);
                values
                    .into_iter()
                    .map(|field| json_cell(&field))
                    .collect::<Result<Vec<_>, _>>()
                    .map(Some)
            }
            JsonRow::Named(values) => {
                let columns: Vec<_> = values.keys().cloned().collect();
                if matches!(self.json_mode, Some(JsonMode::Positional))
                    || matches!(&self.json_mode, Some(JsonMode::Named(previous)) if *previous != columns)
                {
                    return Err(invalid_mode());
                }
                let cells = values
                    .into_values()
                    .map(|field| json_cell(&field))
                    .collect::<Result<Vec<_>, _>>()?;
                let use_names = self.json_mode.is_none() && self.options.header;
                if use_names {
                    self.pending_json_row = Some(cells);
                    let header = columns
                        .iter()
                        .map(|value| Cell::Text {
                            value: value.clone(),
                        })
                        .collect();
                    self.json_mode = Some(JsonMode::Named(columns));
                    Ok(Some(header))
                } else {
                    self.json_mode = Some(JsonMode::Named(columns));
                    Ok(Some(cells))
                }
            }
        }
    }

    fn byte(&mut self) -> Result<Option<u8>, ToolError> {
        let next = self.input.fill_buf()?.first().copied();
        if next.is_some() {
            self.input.consume(1);
            self.offset += 1;
        }
        Ok(next)
    }

    fn non_space(&mut self) -> Result<Option<u8>, ToolError> {
        let start = self.offset;
        while let Some(byte) = self.byte()? {
            if !byte.is_ascii_whitespace() {
                return Ok(Some(byte));
            }
            if self.offset - start > MAX_RECORD_BYTES as u64 {
                return Err(ToolError::invalid("JSON separators exceed the size limit"));
            }
        }
        Ok(None)
    }

    fn frame_array_row(&mut self) -> Result<bool, ToolError> {
        let malformed = || ToolError::invalid("Invalid JSON array framing");
        if self.array_finished {
            return Ok(false);
        }
        let first = !self.array_started;
        let opening = if first {
            if self.non_space()? != Some(b'[') {
                return Err(malformed());
            }
            self.array_started = true;
            self.non_space()?
        } else {
            match self.non_space()? {
                Some(b',') => self.non_space()?,
                Some(b']') => return self.finish_array(),
                _ => return Err(malformed()),
            }
        };
        match opening {
            Some(byte @ (b'[' | b'{')) => self.record.push(byte),
            Some(b']') if first => return self.finish_array(),
            _ => return Err(malformed()),
        }
        let mut depth = 1;
        let mut string = false;
        let mut escaped = false;
        while depth > 0 {
            let byte = self.byte()?.ok_or_else(malformed)?;
            self.record.push(byte);
            if self.record.len() > MAX_RECORD_BYTES {
                return Err(ToolError::invalid("JSON input record exceeds 4 MiB"));
            }
            if string {
                if escaped {
                    escaped = false;
                } else if byte == b'\\' {
                    escaped = true;
                } else if byte == b'"' {
                    string = false;
                }
            } else {
                match byte {
                    b'"' => string = true,
                    b'[' | b'{' => depth += 1,
                    b']' | b'}' => depth -= 1,
                    _ => (),
                }
            }
        }
        Ok(true)
    }

    fn finish_array(&mut self) -> Result<bool, ToolError> {
        self.array_finished = true;
        if self.non_space()?.is_some() {
            return Err(ToolError::invalid("Unexpected input after JSON array"));
        }
        Ok(false)
    }
}
