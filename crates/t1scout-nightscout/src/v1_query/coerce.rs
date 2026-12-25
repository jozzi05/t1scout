//! Coerce v1 `find` string leaves to column types (`parseFloat`, bool, `$exists`).

use t1scout_core::number::FiniteF64;
use t1scout_core::query::{Value, ValueType};

use crate::cast::is_js_whitespace;

use super::error::ParseError;

/// JavaScript `parseFloat`: leading whitespace, optional sign, decimal / exponent prefix.
/// `None` means NaN. Infinity is `Some(±inf)`.
pub(crate) fn parse_float(s: &str) -> Option<f64> {
    let trimmed = s.trim_start_matches(is_js_whitespace);
    if trimmed.is_empty() {
        return None;
    }
    let (sign, rest) = match trimmed.as_bytes().first().copied() {
        Some(b'+') => (1.0, trimmed.get(1..).unwrap_or("")),
        Some(b'-') => (-1.0, trimmed.get(1..).unwrap_or("")),
        _ => (1.0, trimmed),
    };
    if rest.starts_with("Infinity") {
        return Some(sign * f64::INFINITY);
    }
    parse_decimal_prefix(rest).map(|n| sign * n)
}

fn parse_decimal_prefix(s: &str) -> Option<f64> {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    let mut saw_digit = false;
    while bytes.get(i).is_some_and(u8::is_ascii_digit) {
        saw_digit = true;
        i = i.saturating_add(1);
    }
    if bytes.get(i) == Some(&b'.') {
        i = i.saturating_add(1);
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            saw_digit = true;
            i = i.saturating_add(1);
        }
    }
    if !saw_digit {
        return None;
    }
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        let mut j = i.saturating_add(1);
        if matches!(bytes.get(j), Some(b'+' | b'-')) {
            j = j.saturating_add(1);
        }
        let exp_start = j;
        while bytes.get(j).is_some_and(u8::is_ascii_digit) {
            j = j.saturating_add(1);
        }
        if j > exp_start {
            i = j;
        }
    }
    let prefix = s.get(..i)?;
    prefix.parse::<f64>().ok()
}

pub(crate) fn coerce_value(raw: &str, ty: ValueType) -> Result<Value, ParseError> {
    match ty {
        ValueType::Real | ValueType::Integer => coerce_number(raw),
        ValueType::Bool => coerce_bool(raw),
        ValueType::Text => Ok(Value::Text(raw.to_owned())),
        // Instant operands need [`super::dates`] (`InstantSrc` and the operator).
        ValueType::Instant => {
            debug_assert!(false, "Instant operands are coerced in dates");
            Err(ParseError::BadValue)
        }
    }
}

fn coerce_number(raw: &str) -> Result<Value, ParseError> {
    let Some(n) = parse_float(raw) else {
        return Err(ParseError::BadValue);
    };
    FiniteF64::try_from(n)
        .map(Value::Real)
        .map_err(|_| ParseError::BadValue)
}

fn coerce_bool(raw: &str) -> Result<Value, ParseError> {
    if raw.eq_ignore_ascii_case("true") {
        Ok(Value::Bool(true))
    } else if raw.eq_ignore_ascii_case("false") {
        Ok(Value::Bool(false))
    } else {
        Err(ParseError::BadValue)
    }
}

/// `$exists` operands: `true`/`1`/`false`/`0` (case-insensitive); any other spelling is true.
pub(crate) fn exists_flag(raw: &str) -> bool {
    if raw.eq_ignore_ascii_case("true") || raw == "1" {
        true
    } else {
        !(raw.eq_ignore_ascii_case("false") || raw == "0")
    }
}

/// Unanchored greedy `/pattern/flags`. `None` when the value is not a slash regex.
pub(crate) fn slash_parts(value: &str) -> Option<(&str, &str)> {
    let start = value.find('/')?;
    let rest = value.get(start.saturating_add(1)..)?;
    let last = rest.rfind('/')?;
    let pattern = rest.get(..last)?;
    let flags = rest.get(last.saturating_add(1)..)?;
    Some((pattern, flags))
}
