//! v1 query-string decode, `count` and `find` building (issue #135).
//!
//! `decode` builds a bounded tree. `count` is validated with [`count::resolve`]. [`find::build`]
//! turns `find` into a [`t1scout_core::query::Filter`], including Instant operands, the 4-day
//! window and the `_id` rewrite. The parser does not log and runs no SQL.
//! `token` and `secret` are dropped by [`crate::querystring`] and never stored.

mod coerce;
mod count;
mod dates;
pub(crate) mod error;
mod find;
mod id;
mod qs;
mod sort;
mod window;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_build;
#[cfg(test)]
mod tests_dates;
#[cfg(test)]
mod tests_window;

pub(crate) use count::resolve as resolve_count;
pub(crate) use dates::InstantSrc;
pub(crate) use error::ParseError;
pub(crate) use find::{V1Collection, build as build_find};
pub(crate) use qs::RawFind;

use crate::querystring::{self, QsError};

use error::CountShape;
use sort::RawSort;

/// HTTP method class for `count` rules. Writes never call this parser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Method {
    Read,
    Delete,
}

/// Parsed `count` after validation and the legacy rewrites.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Count {
    /// Absent, empty, or `count=0` without a two-sided date window.
    Default,
    /// Explicit limit, already clamped to 100 000.
    Limit(u32),
    /// `count=0` with a two-sided date window. Endpoints clamp this to 100 000.
    Unlimited,
}

/// Which legacy `count` rewrites fired. Both can be set (`count=0?…`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Deprecation {
    pub leading_number: bool,
    pub count_zero: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CountOutcome {
    pub count: Count,
    pub deprecation: Deprecation,
}

/// Decoded v1 query parameters. `find` shape errors stay here until [`Self::find`].
/// The partial `find` tree is kept so `count=0` can still inspect date bounds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct V1Params {
    find: RawFind,
    find_error: Option<ParseError>,
    count: Result<Option<String>, CountShape>,
    find_present: bool,
    sort: RawSort,
}

impl V1Params {
    /// Decode a raw query string (without `?`). Caps on `find`/`count` keys fail here unless
    /// `count` has a shape error (resolved later). A malformed `find` is stored and surfaced
    /// from [`Self::find`].
    pub(crate) fn decode(raw: &str) -> Result<Self, ParseError> {
        let pairs = querystring::decode(raw).map_err(map_qs)?;
        let parsed = qs::parse_pairs(&pairs)?;
        Ok(Self {
            find: parsed.find,
            find_error: parsed.find_error,
            count: parsed.count,
            find_present: parsed.find_present,
            sort: parsed.sort,
        })
    }

    /// The `find` object, or an empty object when `find` is absent. Shape errors surface here.
    pub(crate) fn find(&self) -> Result<&RawFind, ParseError> {
        if let Some(err) = &self.find_error {
            Err(err.clone())
        } else {
            Ok(&self.find)
        }
    }

    /// Mutable `find` for endpoint injection (`set_top` / `remove_top`). Shape errors surface here.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "first used by DELETE /api/v1/entries/{spec} (#143)"
        )
    )]
    pub(crate) fn find_mut(&mut self) -> Result<&mut RawFind, ParseError> {
        if let Some(err) = &self.find_error {
            Err(err.clone())
        } else {
            Ok(&mut self.find)
        }
    }

    /// Partial tree, including keys collected before a shape error. Used by the window check.
    fn find_tree(&self) -> &RawFind {
        &self.find
    }

    /// JavaScript truthiness of `find`: a single `find=` is absent; a non-empty scalar, a repeated
    /// scalar (an array upstream), any object, or a mix of scalar `find` and `find[…]` is present.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "first used by the v1 list routes")
    )]
    pub(crate) fn find_present(&self) -> bool {
        self.find_present
    }

    /// The `sort` keys, resolved by [`sort::resolve`].
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "first used by the v1 entries reads (#143)")
    )]
    fn sort(&self) -> &RawSort {
        &self.sort
    }

    fn count_raw(&self) -> Result<Option<&str>, CountShape> {
        match &self.count {
            Ok(value) => Ok(value.as_deref()),
            Err(shape) => Err(*shape),
        }
    }
}

fn map_qs(err: QsError) -> ParseError {
    match err {
        QsError::TooLong => ParseError::QueryTooLong,
        QsError::TooManyParams => ParseError::TooManyParams,
    }
}
