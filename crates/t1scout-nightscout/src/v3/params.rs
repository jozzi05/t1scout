//! Shared v3 query-string parameters for search, history and read.
//!
//! Decode wraps [`crate::querystring::decode`], then drops `now`. `token` and `secret` are
//! already gone. Duplicate handling stays with the caller. The parser does not log. Functions
//! are sync; M2-24 runs them in `spawn_blocking`.

use t1scout_core::query::MAX_LIMIT;

use crate::cast::is_js_whitespace;
use crate::querystring::{self, QsError};

/// Most names accepted in `fields` (known difference: Nightscout has no such cap).
pub(crate) const MAX_FIELDS: usize = 100;

/// Why a v3 query string was refused before route-specific parsing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ParamError {
    #[error("query string is longer than 16384 bytes")]
    QueryTooLong,
    #[error("query string has more than 1000 parameters")]
    TooManyParams,
    #[error("Parameter limit out of tolerance")]
    LimitOutOfTolerance,
    #[error("duplicate query parameter")]
    Duplicate,
    #[error("too many fields")]
    TooManyFields,
}

/// `fields` projection. Search, history and read share this.
#[derive(Debug, Clone, PartialEq, Eq)]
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

    /// `limit` for search and history (v3-search-040). Absent or exactly empty → [`MAX_LIMIT`].
    pub(crate) fn limit(&self) -> Result<u32, ParamError> {
        let mut seen = None;
        for (key, value) in &self.pairs {
            if key != "limit" {
                continue;
            }
            if seen.is_some() {
                return Err(ParamError::LimitOutOfTolerance);
            }
            seen = Some(value.as_str());
        }
        let Some(raw) = seen else {
            return Ok(MAX_LIMIT);
        };
        if raw.is_empty() {
            return Ok(MAX_LIMIT);
        }
        parse_limit(raw)
    }

    /// `fields` for search, history and read (v3-search-052).
    pub(crate) fn fields(&self) -> Result<Projection, ParamError> {
        let mut seen = None;
        for (key, value) in &self.pairs {
            if key != "fields" {
                continue;
            }
            if seen.is_some() {
                return Err(ParamError::Duplicate);
            }
            seen = Some(value.as_str());
        }
        let Some(raw) = seen else {
            return Ok(Projection::All);
        };
        if raw.is_empty() || raw == "_all" {
            return Ok(Projection::All);
        }
        let names: Vec<String> = raw.split(',').map(str::to_owned).collect();
        if names.len() > MAX_FIELDS {
            return Err(ParamError::TooManyFields);
        }
        Ok(Projection::Only(names))
    }
}

fn parse_limit(raw: &str) -> Result<u32, ParamError> {
    let trimmed = raw.trim_matches(is_js_whitespace);
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ParamError::LimitOutOfTolerance);
    }
    let n = trimmed
        .parse::<u32>()
        .map_err(|_| ParamError::LimitOutOfTolerance)?;
    if n == 0 || n > MAX_LIMIT {
        return Err(ParamError::LimitOutOfTolerance);
    }
    Ok(n)
}

fn map_qs(err: QsError) -> ParamError {
    match err {
        QsError::TooLong => ParamError::QueryTooLong,
        QsError::TooManyParams => ParamError::TooManyParams,
    }
}
