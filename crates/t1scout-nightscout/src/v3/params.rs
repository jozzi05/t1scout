//! Shared v3 query-string parameters for search, history and read.
//!
//! Decode wraps [`crate::querystring::decode`], then drops `now`. `token` and `secret` are
//! already gone. Duplicate handling stays with the caller. The parser does not log. Functions
//! are sync; M2-24 runs them in `spawn_blocking`.

use crate::querystring::{self, QsError};

/// Why a v3 query string was refused before route-specific parsing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ParamError {
    #[error("query string is longer than 16384 bytes")]
    QueryTooLong,
    #[error("query string has more than 1000 parameters")]
    TooManyParams,
}

/// `fields` projection. Search, history and read share this in 136.2.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(dead_code, reason = "first used by v3 fields parsing (136.2)")]
pub(crate) enum Projection {
    All,
    Only(Vec<String>),
}

/// Decoded v3 query pairs. Values are not printed.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct V3Params {
    pairs: Vec<(String, String)>,
}

impl std::fmt::Debug for V3Params {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("V3Params")
            .field("pairs", &self.pairs.len())
            .finish()
    }
}

impl V3Params {
    /// Decode a raw query string (without `?`). Drops `now` after the shared decoder.
    pub(crate) fn decode(raw: &str) -> Result<Self, ParamError> {
        let mut pairs = querystring::decode(raw).map_err(map_qs)?;
        pairs.retain(|(key, _)| key != "now");
        Ok(Self { pairs })
    }

    pub(crate) fn pairs(&self) -> &[(String, String)] {
        &self.pairs
    }
}

fn map_qs(err: QsError) -> ParamError {
    match err {
        QsError::TooLong => ParamError::QueryTooLong,
        QsError::TooManyParams => ParamError::TooManyParams,
    }
}
