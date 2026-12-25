//! Cast a v3 filter operand to the column type (ADR 0006 §5 / §8).

use t1scout_core::number::FiniteF64;
use t1scout_core::query::{CmpOp, Value, ValueType};
use t1scout_core::time::EpochMillis;

use crate::cast::{V3Instant, js_number};

use super::error::SearchError;

/// JavaScript `Date` range, ±8.64e15 ms.
const JS_DATE_MAX_MS: f64 = 8.64e15;

/// Outcome of coercing one comparison operand.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Coerced {
    Value(Value),
    /// `$eq` of a fractional Instant fallback: match nothing.
    EmptyIn,
    /// `$ne` of a fractional Instant fallback: add no leaf.
    OmitLeaf,
}

/// Strip one surrounding `'` pair. Nightscout does this on the whole value.
pub(crate) fn strip_quotes(value: &str) -> &str {
    let bytes = value.as_bytes();
    if bytes.len() >= 2 && bytes.first() == Some(&b'\'') && bytes.last() == Some(&b'\'') {
        value.get(1..value.len().saturating_sub(1)).unwrap_or("")
    } else {
        value
    }
}

pub(super) fn is_quoted(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() >= 2 && bytes.first() == Some(&b'\'') && bytes.last() == Some(&b'\'')
}

/// Repair a `+` offset that arrived as a space (`…T08:00:00 02:00` → `…+02:00`).
pub(crate) fn repair_space_offset(value: &str) -> String {
    let Some(space) = value.rfind(' ') else {
        return value.to_owned();
    };
    let before = value.get(..space).unwrap_or("");
    let after = value.get(space.saturating_add(1)..).unwrap_or("");
    if before.as_bytes().last().is_some_and(u8::is_ascii_digit) && looks_like_offset(after) {
        let mut out = String::with_capacity(value.len());
        out.push_str(before);
        out.push('+');
        out.push_str(after);
        out
    } else {
        value.to_owned()
    }
}

fn looks_like_offset(s: &str) -> bool {
    let bytes = s.as_bytes();
    match bytes {
        [h1, h2] if h1.is_ascii_digit() && h2.is_ascii_digit() => true,
        [h1, h2, m1, m2]
            if h1.is_ascii_digit()
                && h2.is_ascii_digit()
                && m1.is_ascii_digit()
                && m2.is_ascii_digit() =>
        {
            true
        }
        [h1, h2, b':', m1, m2]
            if h1.is_ascii_digit()
                && h2.is_ascii_digit()
                && m1.is_ascii_digit()
                && m2.is_ascii_digit() =>
        {
            true
        }
        _ => false,
    }
}

pub(crate) fn coerce_cmp(ty: ValueType, raw: &str, op: CmpOp) -> Result<Coerced, SearchError> {
    match ty {
        ValueType::Real | ValueType::Integer | ValueType::Bool => {
            if is_quoted(raw) {
                return Err(SearchError::ValueType);
            }
            coerce_plain(ty, raw).map(Coerced::Value)
        }
        ValueType::Text => Ok(Coerced::Value(Value::Text(strip_quotes(raw).to_owned()))),
        ValueType::Instant => coerce_instant(strip_quotes(raw), op),
    }
}

pub(crate) fn coerce_item(ty: ValueType, raw: &str) -> Result<Option<Value>, SearchError> {
    match ty {
        ValueType::Instant => match coerce_instant(raw, CmpOp::Eq)? {
            Coerced::Value(v) => Ok(Some(v)),
            Coerced::EmptyIn | Coerced::OmitLeaf => Ok(None),
        },
        _ => coerce_plain(ty, raw).map(Some),
    }
}

fn coerce_plain(ty: ValueType, raw: &str) -> Result<Value, SearchError> {
    match ty {
        ValueType::Real => {
            let n = js_number(raw).map_err(|_| SearchError::ValueType)?;
            let finite = FiniteF64::try_from(n).map_err(|_| SearchError::ValueType)?;
            Ok(Value::Real(finite))
        }
        ValueType::Integer => {
            let n = js_number(raw).map_err(|_| SearchError::ValueType)?;
            if n.fract() != 0.0 {
                return Err(SearchError::ValueType);
            }
            if n < i64::MIN as f64 || n >= i64::MAX as f64 {
                return Err(SearchError::ValueType);
            }
            #[expect(
                clippy::cast_possible_truncation,
                reason = "whole number checked to fit in i64"
            )]
            Ok(Value::Int(n as i64))
        }
        ValueType::Bool => match raw {
            "true" => Ok(Value::Bool(true)),
            "false" => Ok(Value::Bool(false)),
            _ => Err(SearchError::ValueType),
        },
        ValueType::Text => Ok(Value::Text(raw.to_owned())),
        ValueType::Instant => match coerce_instant(raw, CmpOp::Eq)? {
            Coerced::Value(v) => Ok(v),
            Coerced::EmptyIn | Coerced::OmitLeaf => Err(SearchError::ValueType),
        },
    }
}

fn coerce_instant(raw: &str, op: CmpOp) -> Result<Coerced, SearchError> {
    let repaired = repair_space_offset(raw);
    if let Ok(parsed) = V3Instant::from_str(&repaired) {
        return Ok(Coerced::Value(Value::Instant(parsed.0.at)));
    }
    let Ok(n) = js_number(&repaired) else {
        return Err(SearchError::ValueType);
    };
    let clamped = n.clamp(-JS_DATE_MAX_MS, JS_DATE_MAX_MS);
    if clamped.fract() == 0.0 {
        return Ok(Coerced::Value(Value::Instant(EpochMillis::new(f64_to_ms(
            clamped,
        )))));
    }
    match op {
        CmpOp::Eq => Ok(Coerced::EmptyIn),
        CmpOp::Ne => Ok(Coerced::OmitLeaf),
        CmpOp::Gt | CmpOp::Lte => Ok(Coerced::Value(Value::Instant(EpochMillis::new(f64_to_ms(
            clamped.floor(),
        ))))),
        CmpOp::Gte | CmpOp::Lt => Ok(Coerced::Value(Value::Instant(EpochMillis::new(f64_to_ms(
            clamped.ceil(),
        ))))),
    }
}

fn f64_to_ms(n: f64) -> i64 {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "clamped to ±8.64e15, which fits in i64"
    )]
    {
        n as i64
    }
}
