//! Typed errors from v3 search parsing.
//!
//! Display never includes field names, filter values, `token` or `secret`.

use t1scout_core::query::InvalidQuery;

use crate::v3::params::ParamError;

/// Longest operator echoed in [`SearchError::UnsupportedOperator`].
pub(crate) const MAX_OPERATOR_ECHO: usize = 32;

/// Why a v3 search filter was refused. HTTP mapping is the endpoint's.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum SearchError {
    #[error("{}", unsupported_operator_message(.op))]
    UnsupportedOperator { op: String },
    #[error("duplicate query parameter")]
    Duplicate,
    #[error("unknown or unsupported field")]
    UnknownField,
    #[error("value does not match the field's type")]
    ValueType,
    #[error("operator is not supported on this field")]
    Operator,
    #[error("invalid or unsupported regular expression")]
    Pattern,
    #[error("regular expression is longer than 256 characters")]
    PatternTooLong,
    #[error("filter has more than 32 conditions")]
    TooManyLeaves,
    #[error("filter has more than 128 nodes")]
    TooManyNodes,
    #[error("filter has more than 4 regular expressions")]
    TooManyRegexes,
    #[error("list has more than 100 items")]
    ListTooLong,
    #[error("filter nests deeper than 8 levels")]
    TooDeep,
    #[error("query needs more than 512 parameters")]
    TooManyBinds,
    #[error("more than 8 sort fields")]
    TooManySortKeys,
    #[error("Parameters sort and sort_desc cannot be combined")]
    SortCombined,
    #[error("Parameter skip out of tolerance")]
    SkipOutOfTolerance,
    #[error("Parameter limit out of tolerance")]
    LimitOutOfTolerance,
    #[error("too many fields")]
    TooManyFields,
    #[error("query string is longer than 16384 bytes")]
    QueryTooLong,
    #[error("query string has more than 1000 parameters")]
    TooManyParams,
    /// Never produced by search parsing: the delete chunk size is set by the server, not the request.
    /// Exists so the `From<InvalidQuery>` match stays exhaustive. A future v3 DELETE endpoint
    /// maps it to 500 (server bug), never to 400.
    #[error("delete chunk must be between 1 and 5000")]
    DeleteRows,
}

fn unsupported_operator_message(op: &str) -> String {
    if op.is_empty() {
        "Unsupported filter operator".to_owned()
    } else {
        format!("Unsupported filter operator {op}")
    }
}

impl SearchError {
    pub(crate) fn unsupported_operator(op: &str) -> Self {
        if op.len() <= MAX_OPERATOR_ECHO {
            Self::UnsupportedOperator { op: op.to_owned() }
        } else {
            Self::UnsupportedOperator { op: String::new() }
        }
    }

    pub(crate) fn from_params(err: ParamError) -> Self {
        match err {
            ParamError::QueryTooLong => Self::QueryTooLong,
            ParamError::TooManyParams => Self::TooManyParams,
            ParamError::LimitOutOfTolerance => Self::LimitOutOfTolerance,
            ParamError::Duplicate => Self::Duplicate,
            ParamError::TooManyFields => Self::TooManyFields,
        }
    }
}

impl From<InvalidQuery> for SearchError {
    fn from(err: InvalidQuery) -> Self {
        match err {
            InvalidQuery::UnknownField => Self::UnknownField,
            InvalidQuery::ValueType => Self::ValueType,
            InvalidQuery::Operator => Self::Operator,
            InvalidQuery::Pattern => Self::Pattern,
            InvalidQuery::PatternTooLong => Self::PatternTooLong,
            InvalidQuery::TooManyLeaves => Self::TooManyLeaves,
            InvalidQuery::TooManyNodes => Self::TooManyNodes,
            InvalidQuery::TooManyRegexes => Self::TooManyRegexes,
            InvalidQuery::ListTooLong => Self::ListTooLong,
            InvalidQuery::TooDeep => Self::TooDeep,
            InvalidQuery::TooManyBinds => Self::TooManyBinds,
            InvalidQuery::TooManySortKeys => Self::TooManySortKeys,
            InvalidQuery::Limit => Self::LimitOutOfTolerance,
            InvalidQuery::DeleteRows => Self::DeleteRows,
        }
    }
}
