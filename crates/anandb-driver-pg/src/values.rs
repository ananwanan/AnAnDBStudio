use std::error::Error;

use anandb_core::{DatabaseError, DatabaseValue, MAX_CELL_BYTES, MAX_ROW_BYTES};
use chrono::{Days, NaiveDate};
use serde_json::json;
use tokio_postgres::Row;
use tokio_postgres::types::{FromSql, Kind, Type};

use crate::query_error;

struct Raw<'a>(&'a [u8]);

impl<'a> FromSql<'a> for Raw<'a> {
    fn from_sql(_: &Type, input: &'a [u8]) -> Result<Self, Box<dyn Error + Sync + Send>> {
        Ok(Self(input))
    }

    fn accepts(_: &Type) -> bool {
        true
    }
}

pub fn decode_row(row: &Row) -> Result<Vec<DatabaseValue>, DatabaseError> {
    let mut bytes = 0;
    row.columns()
        .iter()
        .enumerate()
        .map(|(index, column)| {
            let value: Option<Raw<'_>> = row.try_get(index).map_err(query_error)?;
            let cell = match value {
                Some(Raw(raw)) if raw.len() > MAX_CELL_BYTES => {
                    return Err(DatabaseError::limit(
                        "PostgreSQL cell exceeds the capture limit",
                    ));
                }
                Some(Raw(raw)) => decode(column.type_(), raw, 0),
                None => DatabaseValue::Null,
            };
            bytes += value_length(&cell) + 32;
            if bytes > MAX_ROW_BYTES {
                return Err(DatabaseError::limit(
                    "PostgreSQL row exceeds the capture limit",
                ));
            }
            Ok(cell)
        })
        .collect()
}

fn value_length(value: &DatabaseValue) -> usize {
    match value {
        DatabaseValue::Null | DatabaseValue::Boolean(_) => 0,
        DatabaseValue::Integer(value)
        | DatabaseValue::UnsignedInteger(value)
        | DatabaseValue::Decimal(value)
        | DatabaseValue::Real(value)
        | DatabaseValue::Text(value)
        | DatabaseValue::Binary(value)
        | DatabaseValue::EngineText(value)
        | DatabaseValue::Opaque(value) => value.len(),
    }
}

fn decode(kind: &Type, raw: &[u8], depth: usize) -> DatabaseValue {
    use DatabaseValue as Value;

    typed_value(kind, raw, depth).unwrap_or_else(|| Value::Opaque(hex(raw)))
}

fn typed_value(kind: &Type, raw: &[u8], depth: usize) -> Option<DatabaseValue> {
    use DatabaseValue as Value;
    match *kind {
        Type::BOOL => match raw {
            [0] => Some(Value::Boolean(false)),
            [1] => Some(Value::Boolean(true)),
            _ => None,
        },
        Type::INT2 => Some(Value::Integer(i16::from_be_bytes(array(raw)?).to_string())),
        Type::INT4 => Some(Value::Integer(i32::from_be_bytes(array(raw)?).to_string())),
        Type::INT8 => Some(Value::Integer(i64::from_be_bytes(array(raw)?).to_string())),
        Type::OID => Some(Value::UnsignedInteger(
            u32::from_be_bytes(array(raw)?).to_string(),
        )),
        Type::FLOAT4 => Some(Value::Real(f32::from_be_bytes(array(raw)?).to_string())),
        Type::FLOAT8 => Some(Value::Real(f64::from_be_bytes(array(raw)?).to_string())),
        Type::NUMERIC => numeric(raw).map(Value::Decimal),
        Type::BYTEA => Some(Value::Binary(hex(raw))),
        Type::TEXT | Type::VARCHAR | Type::BPCHAR | Type::NAME => std::str::from_utf8(raw)
            .ok()
            .map(str::to_owned)
            .map(Value::Text),
        Type::UUID if raw.len() == 16 => Some(Value::EngineText(format!(
            "{}-{}-{}-{}-{}",
            hex(&raw[..4]),
            hex(&raw[4..6]),
            hex(&raw[6..8]),
            hex(&raw[8..10]),
            hex(&raw[10..])
        ))),
        Type::JSON => std::str::from_utf8(raw)
            .ok()
            .map(str::to_owned)
            .map(Value::EngineText),
        Type::JSONB if raw.first() == Some(&1) => std::str::from_utf8(&raw[1..])
            .ok()
            .map(str::to_owned)
            .map(Value::EngineText),
        Type::DATE => date(i32::from_be_bytes(array(raw)?)).map(Value::EngineText),
        Type::TIME => time(i64::from_be_bytes(array(raw)?)).map(Value::EngineText),
        Type::TIMETZ if raw.len() == 12 => time_with_offset(raw).map(Value::EngineText),
        Type::TIMESTAMP | Type::TIMESTAMPTZ => {
            timestamp(i64::from_be_bytes(array(raw)?), *kind == Type::TIMESTAMPTZ)
                .map(Value::EngineText)
        }
        Type::INTERVAL if raw.len() == 16 => Some(Value::EngineText(format!(
            "{} months {} days {} microseconds",
            i32::from_be_bytes(array(&raw[12..])?),
            i32::from_be_bytes(array(&raw[8..12])?),
            i64::from_be_bytes(array(&raw[..8])?),
        ))),
        _ => match kind.kind() {
            Kind::Enum(_) => std::str::from_utf8(raw)
                .ok()
                .map(str::to_owned)
                .map(Value::EngineText),
            Kind::Domain(base) if depth < 4 => Some(decode(base, raw, depth + 1)),
            Kind::Array(element) if depth < 4 => {
                decode_array(element, raw, depth + 1).map(Value::EngineText)
            }
            _ => None,
        },
    }
}

fn array<const SIZE: usize>(raw: &[u8]) -> Option<[u8; SIZE]> {
    raw.try_into().ok()
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut result = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        result.push(char::from(DIGITS[usize::from(byte >> 4)]));
        result.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    result
}

fn numeric(raw: &[u8]) -> Option<String> {
    use std::fmt::Write;

    let count = usize::from(u16::from_be_bytes(array(raw.get(..2)?)?));
    let weight = i32::from(i16::from_be_bytes(array(raw.get(2..4)?)?));
    let sign = u16::from_be_bytes(array(raw.get(4..6)?)?);
    let scale = usize::from(u16::from_be_bytes(array(raw.get(6..8)?)?));
    let digits = raw.get(8..)?;
    if digits.len() != count * 2 || weight > 16_384 || scale > 16_383 {
        return None;
    }
    match sign {
        0xc000 => return Some("NaN".into()),
        0xd000 => return Some("Infinity".into()),
        0xf000 => return Some("-Infinity".into()),
        0 | 0x4000 => (),
        _ => return None,
    }
    let decimal_group = |position: i32| -> Option<u16> {
        let index = weight - position;
        if index < 0 || index as usize >= count {
            return Some(0);
        }
        let source = index as usize * 2;
        let group = u16::from_be_bytes(array(&digits[source..source + 2])?);
        (group < 10_000).then_some(group)
    };
    let mut output = String::new();
    if sign == 0x4000 {
        output.push('-');
    }
    let high = weight.max(0);
    write!(output, "{}", decimal_group(high)?).ok()?;
    for position in (0..high).rev() {
        write!(output, "{:04}", decimal_group(position)?).ok()?;
    }
    if scale != 0 {
        output.push('.');
        let start = output.len();
        for group in 1..=scale.div_ceil(4) {
            write!(output, "{:04}", decimal_group(-(group as i32))?).ok()?;
        }
        output.truncate(start + scale);
    }
    (output.len() <= MAX_CELL_BYTES).then_some(output)
}

fn take_i32(input: &mut &[u8]) -> Option<i32> {
    let (prefix, rest) = input.split_at_checked(4)?;
    *input = rest;
    Some(i32::from_be_bytes(array(prefix)?))
}

fn decode_array(element: &Type, mut raw: &[u8], depth: usize) -> Option<String> {
    let dimensions = usize::try_from(take_i32(&mut raw)?).ok()?;
    let _has_null = take_i32(&mut raw)?;
    let oid = u32::try_from(take_i32(&mut raw)?).ok()?;
    if dimensions > 6 || oid != element.oid() {
        return None;
    }
    let mut ranges = Vec::with_capacity(dimensions);
    let mut count = if dimensions == 0 { 0usize } else { 1usize };
    for _ in 0..dimensions {
        let length = usize::try_from(take_i32(&mut raw)?).ok()?;
        let lower = take_i32(&mut raw)?;
        count = count.checked_mul(length)?;
        if count > 2048 {
            return None;
        }
        ranges.push((lower, length));
    }
    let mut cells = Vec::with_capacity(count);
    let mut bytes = 0;
    for _ in 0..count {
        let length = take_i32(&mut raw)?;
        if length == -1 {
            cells.push(DatabaseValue::Null);
        } else {
            let (value, remaining) = raw.split_at_checked(usize::try_from(length).ok()?)?;
            let value = decode(element, value, depth);
            bytes += serde_json::to_vec(&value).ok()?.len();
            if bytes > MAX_CELL_BYTES {
                return None;
            }
            cells.push(value);
            raw = remaining;
        }
    }
    if !raw.is_empty() {
        return None;
    }
    let text = json!({ "dimensions": ranges, "values": cells }).to_string();
    (text.len() <= MAX_CELL_BYTES).then_some(text)
}

fn date(days: i32) -> Option<String> {
    let origin = NaiveDate::from_ymd_opt(2000, 1, 1)?;
    match days {
        i32::MIN => Some("-infinity".into()),
        i32::MAX => Some("infinity".into()),
        value if value < 0 => origin
            .checked_sub_days(Days::new(u64::from(value.unsigned_abs())))
            .map(|date| date.to_string()),
        value => origin
            .checked_add_days(Days::new(value as u64))
            .map(|date| date.to_string()),
    }
}

fn time(micros: i64) -> Option<String> {
    if !(0..=86_400_000_000).contains(&micros) {
        return None;
    }
    let seconds = micros / 1_000_000;
    Some(format!(
        "{:02}:{:02}:{:02}.{:06}",
        seconds / 3600,
        (seconds / 60) % 60,
        seconds % 60,
        micros % 1_000_000
    ))
}

fn time_with_offset(raw: &[u8]) -> Option<String> {
    let local = time(i64::from_be_bytes(array(raw.get(..8)?)?))?;
    let west = i32::from_be_bytes(array(raw.get(8..)?)?).checked_neg()?;
    let sign = if west < 0 { '-' } else { '+' };
    let seconds = west.unsigned_abs();
    if seconds >= 24 * 3600 {
        return None;
    }
    let tail = seconds % 60;
    let mut result = format!(
        "{local}{sign}{:02}:{:02}",
        seconds / 3600,
        (seconds / 60) % 60
    );
    if tail != 0 {
        result.push_str(&format!(":{tail:02}"));
    }
    Some(result)
}

fn timestamp(micros: i64, with_zone: bool) -> Option<String> {
    match micros {
        i64::MIN => Some("-infinity".into()),
        i64::MAX => Some("infinity".into()),
        value => {
            const DAY: i64 = 86_400_000_000;
            let date = date(i32::try_from(value.div_euclid(DAY)).ok()?)?;
            let time = time(value.rem_euclid(DAY))?;
            let suffix = if with_zone { "+00:00" } else { "" };
            Some(format!("{date} {time}{suffix}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_decimal_digits_and_scale() {
        let digits = [0, 4, 0, 1, 0x40, 0, 0, 6, 0, 12, 13, 128, 22, 46, 35, 40];
        assert_eq!(numeric(&digits).as_deref(), Some("-123456.567890"));
        let tiny = [0, 1, 0xff, 0xfe, 0, 0, 0, 8, 0, 7];
        assert_eq!(numeric(&tiny).as_deref(), Some("0.00000007"));
    }

    #[test]
    fn preserves_negative_epoch_and_infinity() {
        assert_eq!(
            timestamp(-1, true).as_deref(),
            Some("1999-12-31 23:59:59.999999+00:00")
        );
        assert_eq!(date(i32::MAX).as_deref(), Some("infinity"));
    }
    #[test]
    fn retains_seconds_and_direction_in_time_offsets() {
        let mut input = 86_400_000_000_i64.to_be_bytes().to_vec();
        input.extend((-20_701_i32).to_be_bytes());
        assert_eq!(
            time_with_offset(&input).as_deref(),
            Some("24:00:00.000000+05:45:01")
        );
    }
}
