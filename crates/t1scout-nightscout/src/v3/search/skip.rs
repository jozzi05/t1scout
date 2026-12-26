//! v3 search `skip` (v3-search-041).
//!
//! Nightscout accepts a value when JavaScript `Number(value)` is not NaN and `>= 0`, then takes
//! `parseInt(value, 10)`. Decimal literals go through [`crate::cast::js_number`]. Hex, binary,
//! octal and `Infinity` are checked here because `js_number` only accepts decimal forms.

use crate::cast::{CastError, is_js_whitespace, js_number};
use crate::v3::params::V3Params;

use super::error::SearchError;

/// `skip`: absent or empty → 0. Duplicate → the skip 400.
pub(crate) fn skip(params: &V3Params) -> Result<u64, SearchError> {
    let mut seen = None;
    for (key, value) in params.pairs() {
        if key != "skip" {
            continue;
        }
        if seen.is_some() {
            return Err(SearchError::SkipOutOfTolerance);
        }
        seen = Some(value.as_str());
    }
    let Some(raw) = seen else {
        return Ok(0);
    };
    if raw.is_empty() {
        return Ok(0);
    }
    parse_skip(raw)
}

fn parse_skip(raw: &str) -> Result<u64, SearchError> {
    let trimmed = raw.trim_matches(is_js_whitespace);
    if trimmed.is_empty() {
        return Err(SearchError::SkipOutOfTolerance);
    }
    if !js_number_is_non_negative(trimmed) {
        return Err(SearchError::SkipOutOfTolerance);
    }
    parse_int_10(trimmed).ok_or(SearchError::SkipOutOfTolerance)
}

/// `Number(s)` is not NaN and `>= 0`. `s` is already trimmed and non-empty.
fn js_number_is_non_negative(s: &str) -> bool {
    if let Some(negative) = js_infinity(s) {
        return !negative;
    }
    if is_non_decimal(s) {
        return true;
    }
    match js_number(s) {
        Ok(n) => n >= 0.0,                                // `-0.0 >= 0.0` is true
        Err(CastError::NotFinite) => !s.starts_with('-'), // `1e400`
        Err(_) => false,
    }
}

fn js_infinity(s: &str) -> Option<bool> {
    let (negative, rest) = if let Some(rest) = s.strip_prefix('-') {
        (true, rest)
    } else if let Some(rest) = s.strip_prefix('+') {
        (false, rest)
    } else {
        (false, s)
    };
    (rest == "Infinity").then_some(negative)
}

fn is_non_decimal(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() < 3 || bytes.first() != Some(&b'0') {
        return false;
    }
    let digits = bytes.get(2..).unwrap_or(&[]);
    if digits.is_empty() {
        return false;
    }
    match bytes.get(1) {
        Some(b'x' | b'X') => digits.iter().all(u8::is_ascii_hexdigit),
        Some(b'b' | b'B') => digits.iter().all(|b| matches!(b, b'0' | b'1')),
        Some(b'o' | b'O') => digits.iter().all(|b| matches!(b, b'0'..=b'7')),
        _ => false,
    }
}

/// JavaScript `parseInt(s, 10)` on an already-trimmed string: optional sign, then ASCII digits;
/// stop at the first non-digit. Overflow saturates at [`u64::MAX`].
fn parse_int_10(trimmed: &str) -> Option<u64> {
    let unsigned = if let Some(rest) = trimmed.strip_prefix('+') {
        rest
    } else if let Some(rest) = trimmed.strip_prefix('-') {
        rest
    } else {
        trimmed
    };
    let end = unsigned
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(unsigned.len());
    let digits = unsigned.get(..end)?;
    if digits.is_empty() {
        return None;
    }
    Some(digits.parse::<u64>().unwrap_or(u64::MAX))
}
