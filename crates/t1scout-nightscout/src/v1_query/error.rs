//! Typed errors from v1 query-string decode, `count` validation and `find` building.
//!
//! Display and Debug never include field values, regex source, `token` or `secret`.

use t1scout_core::query::InvalidQuery;

/// Where an unsupported operator appeared (v1-query-042).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OperatorWhere {
    Query,
    FieldFilter,
}

/// Nightscout v1 JSON error body. Query-validation errors omit `description`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub(crate) struct ErrorBody {
    pub status: u16,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// Why a v1 query string, `count` or `find` was refused. HTTP mapping is the endpoint's.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ParseError {
    #[error("query string is longer than 16384 bytes")]
    QueryTooLong,
    #[error("query string has more than 1000 parameters")]
    TooManyParams,
    #[error("query key is nested deeper than 5 levels")]
    KeyTooDeep,
    #[error("query key is longer than 128 characters")]
    KeyTooLong,
    #[error("query operator token is longer than 32 characters")]
    TokenTooLong,
    #[error("query list index is out of range")]
    IndexTooLarge,
    #[error("count must be a whole number of documents, 0 or greater")]
    BadCountRead,
    #[error("count must be a whole number of documents, 1 or greater")]
    BadCountDelete,
    #[error("find must be an object")]
    FindNotObject,
    #[error("duplicate find leaf")]
    DuplicateFindLeaf,
    #[error("mixed find array forms")]
    MixedFindArray,
    #[error("Server-side JavaScript is not allowed in database queries")]
    JavaScript,
    #[error("{}", operator_message(.op, *.at))]
    UnsupportedOperator { op: String, at: OperatorWhere },
    #[error("unknown or unsupported field")]
    UnknownField,
    #[error("bad value in find")]
    BadValue,
    #[error("invalid date in find")]
    BadDate,
    #[error("invalid or unsupported regular expression")]
    BadRegex,
    #[error(
        "sort supports only one sort[date] key, with 1, -1, asc, desc, ascending or descending"
    )]
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "first used by the v1 entries reads (#143)")
    )]
    BadSort,
    #[error(transparent)]
    Invalid(#[from] InvalidQuery),
}

impl ParseError {
    pub(crate) fn bad_count(delete: bool) -> Self {
        if delete {
            Self::BadCountDelete
        } else {
            Self::BadCountRead
        }
    }

    pub(crate) fn unsupported(op: &str, at: OperatorWhere) -> Self {
        Self::UnsupportedOperator {
            op: echo_op(op),
            at,
        }
    }

    /// v1-query-110 for `Bad count`; v1-query-111 (no `description`) for every other refusal.
    pub(crate) fn body(&self) -> ErrorBody {
        match self {
            Self::BadCountRead | Self::BadCountDelete => ErrorBody {
                status: 400,
                message: "Bad count".to_owned(),
                description: Some(self.to_string()),
            },
            other => ErrorBody {
                status: 400,
                message: other.to_string(),
                description: None,
            },
        }
    }
}

fn operator_message(op: &str, at: OperatorWhere) -> String {
    let place = match at {
        OperatorWhere::Query => "query",
        OperatorWhere::FieldFilter => "field filter",
    };
    format!(
        "Query operator {op} is not supported by the Nightscout API v1 {place}. Supported operators: $and $or (top level), $eq $ne $gt $gte $lt $lte $in $nin $regex $options $exists $type (on a field)."
    )
}

/// Echo `op` only when it is ≤ 32 chars of `[A-Za-z0-9_$.]`; otherwise `?`.
fn echo_op(op: &str) -> String {
    if op.chars().count() <= 32
        && op
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$' | b'.'))
    {
        op.to_owned()
    } else {
        "?".to_owned()
    }
}

/// `count` was present but not a single string (duplicate keys or bracketed `count[…]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CountShape {
    Duplicate,
    NotString,
}
