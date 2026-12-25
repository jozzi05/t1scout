//! Instant operands for v1 `find`: NsNumber (`parseFloat`) and NsDate (query Instant text).
//!
//! Query bounds round fractional milliseconds by operator. Write-side TimeClip truncation is
//! not used here. The parser runs no SQL.

use t1scout_core::query::{CmpOp, Value};
use t1scout_core::time::DocInstant;

use crate::cast::parse_query_ns_date;

use super::coerce::parse_float;
use super::error::ParseError;

/// How an Instant column reads its query operand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InstantSrc {
    /// `parseFloat` → epoch ms (entries `date`, `mills`, `srvCreated`, `srvModified`).
    NsNumber,
    /// Query Instant text: ISO / RFC 2822, or a numeric string at or after 2000 (KD-1).
    NsDate,
}

/// Rounding / drop rule for one Instant operand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InstantBound {
    Cmp(CmpOp),
    In,
    Nin,
}

/// Coerce one Instant operand. `Ok(None)` means drop this item (`$eq`/`$in`/`$ne`/`$nin` fraction).
pub(crate) fn coerce_instant(
    raw: &str,
    src: InstantSrc,
    bound: InstantBound,
) -> Result<Option<Value>, ParseError> {
    let n = match src {
        InstantSrc::NsNumber => parse_ns_number(raw)?,
        InstantSrc::NsDate => parse_ns_date(raw)?,
    };
    apply_bound(n, bound, src)
}

fn parse_ns_number(raw: &str) -> Result<f64, ParseError> {
    let Some(n) = parse_float(raw) else {
        return Err(ParseError::BadValue);
    };
    if !n.is_finite() {
        return Err(ParseError::BadValue);
    }
    Ok(n)
}

fn parse_ns_date(raw: &str) -> Result<f64, ParseError> {
    parse_query_ns_date(raw).map_err(|_| ParseError::BadDate)
}

fn apply_bound(n: f64, bound: InstantBound, src: InstantSrc) -> Result<Option<Value>, ParseError> {
    debug_assert!(n.is_finite());
    if is_whole(n) {
        return whole_instant(n, src).map(Some);
    }
    match bound {
        InstantBound::Cmp(CmpOp::Gte | CmpOp::Lt) => whole_instant(n.ceil(), src).map(Some),
        InstantBound::Cmp(CmpOp::Gt | CmpOp::Lte) => whole_instant(n.floor(), src).map(Some),
        InstantBound::Cmp(CmpOp::Eq | CmpOp::Ne) | InstantBound::In | InstantBound::Nin => Ok(None),
    }
}

fn is_whole(n: f64) -> bool {
    n.fract() == 0.0
}

fn whole_instant(n: f64, src: InstantSrc) -> Result<Value, ParseError> {
    let err = match src {
        InstantSrc::NsNumber => ParseError::BadValue,
        InstantSrc::NsDate => ParseError::BadDate,
    };
    let Some(ms) = whole_ms(n) else {
        return Err(err);
    };
    let at = DocInstant::new(ms).map_err(|_| err)?;
    Ok(Value::Instant(at.get()))
}

fn whole_ms(n: f64) -> Option<i64> {
    if !n.is_finite() || n.fract() != 0.0 {
        return None;
    }
    // KD-8 endpoints are integers well inside the f64 integer range.
    if n < DocInstant::MIN as f64 || n > DocInstant::MAX as f64 {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "n is finite, integral, and inside KD-8, so it fits i64"
    )]
    Some(n as i64)
}
