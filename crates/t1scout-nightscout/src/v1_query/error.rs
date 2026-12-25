//! Typed errors from v1 query-string decode and `count` validation.
//!
//! Display and Debug never include field values, `token` or `secret`.

/// Why a v1 query string or `count` was refused. HTTP mapping is the endpoint's.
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
}

impl ParseError {
    pub(crate) fn bad_count(delete: bool) -> Self {
        if delete {
            Self::BadCountDelete
        } else {
            Self::BadCountRead
        }
    }
}

/// `count` was present but not a single string (duplicate keys or bracketed `count[…]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CountShape {
    Duplicate,
    NotString,
}
