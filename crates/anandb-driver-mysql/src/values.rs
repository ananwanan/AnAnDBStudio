use anandb_core::{DatabaseError, DatabaseValue, MAX_CELL_BYTES, QueryColumn};
use mysql_async::{
    Column, Row, Value,
    consts::{ColumnFlags, ColumnType},
};

const MAX_COLUMNS: usize = 2048;
const MAX_ROW_BYTES: usize = 1024 * 1024;

pub(crate) fn columns(columns: &[Column]) -> Result<Vec<QueryColumn>, DatabaseError> {
    if columns.len() > MAX_COLUMNS {
        return Err(DatabaseError::limit(
            "MySQL result has more than 2048 columns",
        ));
    }
    columns
        .iter()
        .map(|column| {
            Ok(QueryColumn {
                name: std::str::from_utf8(column.name_ref())
                    .map_err(|_| DatabaseError::invalid("Unsupported result-column name encoding"))?
                    .to_owned(),
                type_name: type_name(column),
            })
        })
        .collect()
}

pub(crate) fn decode_row(
    row: Row,
    columns: &[Column],
) -> Result<Vec<DatabaseValue>, DatabaseError> {
    let values = row.unwrap();
    if values.len() != columns.len() {
        return Err(DatabaseError::invalid(
            "MySQL row has unexpected column count",
        ));
    }
    let size: usize = values
        .iter()
        .map(|value| match value {
            // Hex output needs two bytes per input byte.
            Value::Bytes(bytes) => bytes.len() * 2,
            _ => 32,
        })
        .sum();
    if size > MAX_ROW_BYTES {
        return Err(DatabaseError::limit(
            "MySQL row exceeds the 1 MiB transport budget",
        ));
    }
    values
        .into_iter()
        .zip(columns)
        .map(|(value, column)| decode_value(value, column))
        .collect()
}

fn is_boolean(column: &Column) -> bool {
    use ColumnType::MYSQL_TYPE_TINY;
    column.column_type() == MYSQL_TYPE_TINY && column.column_length() == 1
}

fn is_binary(column: &Column) -> bool {
    use ColumnType::*;
    match column.column_type() {
        MYSQL_TYPE_BIT | MYSQL_TYPE_GEOMETRY => true,
        MYSQL_TYPE_STRING
        | MYSQL_TYPE_VAR_STRING
        | MYSQL_TYPE_VARCHAR
        | MYSQL_TYPE_BLOB
        | MYSQL_TYPE_TINY_BLOB
        | MYSQL_TYPE_MEDIUM_BLOB
        | MYSQL_TYPE_LONG_BLOB => {
            // BINARY collation suffixes do not make text columns binary.
            column.character_set() == 63
        }
        _ => false,
    }
}

fn type_name(column: &Column) -> String {
    use ColumnType::*;
    let name = match column.column_type() {
        MYSQL_TYPE_TINY if is_boolean(column) => "TINYINT(1)",
        MYSQL_TYPE_TINY => "TINYINT",
        MYSQL_TYPE_SHORT => "SMALLINT",
        MYSQL_TYPE_INT24 => "MEDIUMINT",
        MYSQL_TYPE_LONG => "INT",
        MYSQL_TYPE_LONGLONG => "BIGINT",
        MYSQL_TYPE_DECIMAL | MYSQL_TYPE_NEWDECIMAL => "DECIMAL",
        MYSQL_TYPE_FLOAT => "FLOAT",
        MYSQL_TYPE_DOUBLE => "DOUBLE",
        MYSQL_TYPE_BIT => "BIT",
        MYSQL_TYPE_YEAR => "YEAR",
        MYSQL_TYPE_DATE | MYSQL_TYPE_NEWDATE => "DATE",
        MYSQL_TYPE_TIME | MYSQL_TYPE_TIME2 => "TIME",
        MYSQL_TYPE_DATETIME | MYSQL_TYPE_DATETIME2 => "DATETIME",
        MYSQL_TYPE_TIMESTAMP | MYSQL_TYPE_TIMESTAMP2 => "TIMESTAMP",
        MYSQL_TYPE_JSON => "JSON",
        MYSQL_TYPE_NULL => "NULL",
        MYSQL_TYPE_GEOMETRY => "GEOMETRY",
        MYSQL_TYPE_ENUM => "ENUM",
        MYSQL_TYPE_SET => "SET",
        MYSQL_TYPE_STRING if column.flags().contains(ColumnFlags::ENUM_FLAG) => "ENUM",
        MYSQL_TYPE_STRING if column.flags().contains(ColumnFlags::SET_FLAG) => "SET",
        MYSQL_TYPE_STRING if is_binary(column) => "BINARY",
        MYSQL_TYPE_STRING => "CHAR",
        MYSQL_TYPE_VAR_STRING | MYSQL_TYPE_VARCHAR if is_binary(column) => "VARBINARY",
        MYSQL_TYPE_VAR_STRING | MYSQL_TYPE_VARCHAR => "VARCHAR",
        MYSQL_TYPE_TINY_BLOB if is_binary(column) => "TINYBLOB",
        MYSQL_TYPE_MEDIUM_BLOB if is_binary(column) => "MEDIUMBLOB",
        MYSQL_TYPE_LONG_BLOB if is_binary(column) => "LONGBLOB",
        MYSQL_TYPE_BLOB if is_binary(column) => "BLOB",
        MYSQL_TYPE_TINY_BLOB => "TINYTEXT",
        MYSQL_TYPE_MEDIUM_BLOB => "MEDIUMTEXT",
        MYSQL_TYPE_LONG_BLOB => "LONGTEXT",
        MYSQL_TYPE_BLOB => "TEXT",
        _ => "MYSQL WIRE VALUE",
    };
    if column.flags().contains(ColumnFlags::UNSIGNED_FLAG)
        && matches!(
            name,
            "TINYINT"
                | "TINYINT(1)"
                | "SMALLINT"
                | "MEDIUMINT"
                | "INT"
                | "BIGINT"
                | "DECIMAL"
                | "FLOAT"
                | "DOUBLE"
        )
    {
        format!("{name} UNSIGNED")
    } else {
        name.to_owned()
    }
}

fn decode_value(value: Value, column: &Column) -> Result<DatabaseValue, DatabaseError> {
    use ColumnType::*;
    let data = match value {
        Value::NULL => DatabaseValue::Null,
        Value::Int(value) if is_boolean(column) && (value == 0 || value == 1) => {
            DatabaseValue::Boolean(value != 0)
        }
        Value::UInt(value) if is_boolean(column) && value <= 1 => {
            DatabaseValue::Boolean(value != 0)
        }
        Value::Int(value) if column.flags().contains(ColumnFlags::UNSIGNED_FLAG) && value >= 0 => {
            DatabaseValue::UnsignedInteger(value.to_string())
        }
        Value::Int(value) => DatabaseValue::Integer(value.to_string()),
        Value::UInt(value) => DatabaseValue::UnsignedInteger(value.to_string()),
        Value::Float(value) => DatabaseValue::Real(value.to_string()),
        Value::Double(value) => DatabaseValue::Real(value.to_string()),
        Value::Date(year, month, day, hour, minute, second, micros) => {
            let date = format!("{year:04}-{month:02}-{day:02}");
            if matches!(column.column_type(), MYSQL_TYPE_DATE | MYSQL_TYPE_NEWDATE) {
                DatabaseValue::EngineText(date)
            } else {
                let mut date_and_time = format!("{date} {hour:02}:{minute:02}:{second:02}");
                fraction(&mut date_and_time, micros, column.decimals());
                DatabaseValue::EngineText(date_and_time)
            }
        }
        Value::Time(negative, days, hours, minute, second, micros) => {
            let sign = if negative { "-" } else { "" };
            let hours = u64::from(days) * 24 + u64::from(hours);
            let mut time = format!("{sign}{hours:02}:{minute:02}:{second:02}");
            fraction(&mut time, micros, column.decimals());
            DatabaseValue::EngineText(time)
        }
        Value::Bytes(bytes) => {
            if bytes.len() > MAX_CELL_BYTES {
                return Err(DatabaseError::limit("MySQL result cell exceeds 64 KiB"));
            }
            if is_binary(column) {
                DatabaseValue::Binary(hex(&bytes))
            } else {
                match String::from_utf8(bytes) {
                    Err(error) => DatabaseValue::Opaque(hex(error.as_bytes())),
                    Ok(text) => match column.column_type() {
                        MYSQL_TYPE_TINY if is_boolean(column) && (text == "0" || text == "1") => {
                            DatabaseValue::Boolean(text == "1")
                        }
                        MYSQL_TYPE_TINY | MYSQL_TYPE_SHORT | MYSQL_TYPE_INT24 | MYSQL_TYPE_LONG
                        | MYSQL_TYPE_LONGLONG | MYSQL_TYPE_YEAR => {
                            if column.flags().contains(ColumnFlags::UNSIGNED_FLAG) {
                                DatabaseValue::UnsignedInteger(text)
                            } else {
                                DatabaseValue::Integer(text)
                            }
                        }
                        MYSQL_TYPE_DECIMAL | MYSQL_TYPE_NEWDECIMAL => DatabaseValue::Decimal(text),
                        MYSQL_TYPE_FLOAT | MYSQL_TYPE_DOUBLE => DatabaseValue::Real(text),
                        MYSQL_TYPE_DATE
                        | MYSQL_TYPE_NEWDATE
                        | MYSQL_TYPE_DATETIME
                        | MYSQL_TYPE_DATETIME2
                        | MYSQL_TYPE_TIMESTAMP
                        | MYSQL_TYPE_TIMESTAMP2
                        | MYSQL_TYPE_TIME
                        | MYSQL_TYPE_TIME2
                        | MYSQL_TYPE_JSON
                        | MYSQL_TYPE_ENUM
                        | MYSQL_TYPE_SET => DatabaseValue::EngineText(text),
                        MYSQL_TYPE_STRING
                        | MYSQL_TYPE_VAR_STRING
                        | MYSQL_TYPE_VARCHAR
                        | MYSQL_TYPE_BLOB
                        | MYSQL_TYPE_TINY_BLOB
                        | MYSQL_TYPE_MEDIUM_BLOB
                        | MYSQL_TYPE_LONG_BLOB => DatabaseValue::Text(text),
                        _ => DatabaseValue::Opaque(hex(text.as_bytes())),
                    },
                }
            }
        }
    };
    Ok(data)
}

fn fraction(value: &mut String, micros: u32, decimals: u8) {
    if decimals > 0 {
        let fraction = format!("{micros:06}");
        value.push('.');
        value.push_str(&fraction[..usize::from(decimals.min(6))]);
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(char::from(DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(DIGITS[usize::from(byte & 15)]));
    }
    out
}
