//! v1 `count` validation and the two legacy rewrites (v1-query-030…037).

use crate::cast::is_js_whitespace;

use super::error::ParseError;
use super::qs::{RawFind, RawNode};
use super::{Count, CountOutcome, Deprecation, Method, V1Params};

/// Largest integer JavaScript considers safe (`Number.MAX_SAFE_INTEGER`).
const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;
/// ADR 0006 §7: explicit v1 `count` is clamped, not refused.
pub(crate) const COUNT_CLAMP: u32 = 100_000;

const DATE_FIELDS: [&str; 8] = [
    "date",
    "dateString",
    "created_at",
    "mills",
    "sysTime",
    "startDate",
    "srvCreated",
    "srvModified",
];

/// Validate `count` for a read or a delete. Call before `find` is built: a bad count wins.
pub(crate) fn resolve(params: &V1Params, method: Method) -> Result<CountOutcome, ParseError> {
    let delete = method == Method::Delete;
    let raw = match params.count_raw() {
        Err(_) => return Err(ParseError::bad_count(delete)),
        Ok(None) => {
            return Ok(CountOutcome {
                count: Count::Default,
                deprecation: Deprecation::default(),
            });
        }
        Ok(Some(raw)) => raw,
    };
    if raw.is_empty() {
        return Ok(CountOutcome {
            count: Count::Default,
            deprecation: Deprecation::default(),
        });
    }

    let mut deprecation = Deprecation::default();
    let mut value = raw;
    if method == Method::Read
        && let Some(leading) = leading_count(raw)
    {
        deprecation.leading_number = true;
        value = leading;
    }

    if method == Method::Read && is_zero_count(value) {
        deprecation.count_zero = true;
        let count = if has_date_window(params) {
            Count::Unlimited
        } else {
            Count::Default
        };
        return Ok(CountOutcome { count, deprecation });
    }

    let Some(n) = parse_whole(value) else {
        return Err(ParseError::bad_count(delete));
    };
    // Read `count=0` already returned above. A remaining 0 is DELETE.
    if n == 0 {
        return Err(ParseError::BadCountDelete);
    }
    Ok(CountOutcome {
        count: Count::Limit(clamp(n)),
        deprecation,
    })
}

fn clamp(n: u64) -> u32 {
    let capped = n.min(u64::from(COUNT_CLAMP));
    u32::try_from(capped).unwrap_or(COUNT_CLAMP)
}

fn trim_js(s: &str) -> &str {
    s.trim_matches(is_js_whitespace)
}

fn leading_count(value: &str) -> Option<&str> {
    let trimmed = value.trim_start_matches(is_js_whitespace);
    let digits_end = trimmed
        .char_indices()
        .find(|(_, c)| !c.is_ascii_digit())
        .map(|(i, _)| i)
        .unwrap_or(trimmed.len());
    if digits_end == 0 {
        return None;
    }
    let digits = trimmed.get(..digits_end)?;
    let rest = trimmed.get(digits_end..)?;
    rest.starts_with('?').then_some(digits)
}

fn is_zero_count(value: &str) -> bool {
    let trimmed = trim_js(value);
    !trimmed.is_empty() && trimmed.bytes().all(|b| b == b'0')
}

pub(crate) fn parse_whole(value: &str) -> Option<u64> {
    let trimmed = trim_js(value);
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n = trimmed.parse::<u64>().ok()?;
    (n <= MAX_SAFE_INTEGER).then_some(n)
}

fn has_date_window(params: &V1Params) -> bool {
    date_window_in(params.find_tree())
}

fn date_window_in(find: &RawFind) -> bool {
    DATE_FIELDS.iter().any(|field| {
        let Some(range @ RawNode::Object(_)) = find.get(field) else {
            return false;
        };
        let lower = range.get("$gte").is_some() || range.get("$gt").is_some();
        let upper = range.get("$lte").is_some() || range.get("$lt").is_some();
        lower && upper
    })
}
