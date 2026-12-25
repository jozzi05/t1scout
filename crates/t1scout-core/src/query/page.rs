//! Keyset page requests and opaque resume cursors.

use super::column::Column;
use super::filter::{Filter, SortKey, Visibility};
use super::{InvalidQuery, MAX_BINDS, MAX_LIMIT, MAX_SORT_KEYS};
use crate::id::CoreId;

/// One decoded sort-key cell. Distinct from [`super::Value`]: cursor cells are SQLite storage
/// classes, not filter operands. `Bool` columns decode as `Int` (0/1). `Instant` columns decode
/// as `Int` (epoch ms).
#[derive(Debug, Clone, PartialEq)]
pub enum KeyValue {
    Null,
    Int(i64),
    Real(f64),
    Text(String),
}

/// Opaque resume token for [`super::search_page`]. Built by the engine from the last returned
/// row of a page. Callers do not inspect SQL aliases.
#[derive(Debug, Clone, PartialEq)]
pub struct Cursor {
    keys: Vec<KeyValue>,
    id: CoreId,
}

impl Cursor {
    /// Test constructor. [`super::search_page`] rejects a cursor whose `keys.len()` differs from
    /// `q.sort.len()` with [`super::QueryError::Cursor`].
    pub(crate) fn new(keys: Vec<KeyValue>, id: CoreId) -> Self {
        Self { keys, id }
    }

    pub fn keys(&self) -> &[KeyValue] {
        &self.keys
    }

    pub fn id(&self) -> CoreId {
        self.id
    }
}

/// One keyset page. `next` is `Some` only when the statement returned `limit + 1` rows.
#[derive(Debug, Clone, PartialEq)]
pub struct Page<R> {
    pub rows: Vec<R>,
    pub next: Option<Cursor>,
}

/// Keyset page request. No `skip`: resume is `after`.
#[derive(Debug, Clone, PartialEq)]
pub struct PageQuery<C> {
    pub filter: Filter<C>,
    pub visibility: Visibility,
    /// Without the final core `id`: the engine appends it in the last key's direction (`ASC` when
    /// empty).
    pub sort: Vec<SortKey<C>>,
    /// Must be in `1..=MAX_LIMIT`.
    pub limit: u32,
    /// When `true`, page 2+ renders the leading sort column with unary `+` in the range
    /// prefix and keyset, so those predicates stay residual and SQLite keeps the filter's
    /// access path. Used when the filter bounds a different column (Nightscout `dateString`)
    /// and does not bound the leading sort column. Date-bounded paging leaves this `false`.
    pub residual_leading_sort: bool,
}

impl<C: Column> PageQuery<C> {
    /// Same filter/sort/limit checks as [`super::Query::validate`]. Bind count is
    /// **cursor-independent**: `filter_binds + (n+1)*(n+2)/2 + 2`, where `n = sort.len()`. The
    /// `(n+1)*(n+2)/2` term is the worst-case keyset `OR` (every compared cell non-NULL); `+ 2`
    /// is the `NOT NULL` leading-key range prefix and `LIMIT`. Page 1 passing this check implies
    /// every later page passes. Returns that worst-case bind count.
    /// [`InvalidQuery::TooManyBinds`] when it exceeds [`MAX_BINDS`].
    pub fn validate(&self) -> Result<usize, InvalidQuery> {
        let filter_binds = self.filter.validate()?;
        if self.sort.len() > MAX_SORT_KEYS {
            return Err(InvalidQuery::TooManySortKeys);
        }
        for key in &self.sort {
            super::filter::check_plain(key.col)?;
        }
        if !(1..=MAX_LIMIT).contains(&self.limit) {
            return Err(InvalidQuery::Limit);
        }
        let n = self.sort.len();
        let keyset = n
            .saturating_add(1)
            .saturating_mul(n.saturating_add(2))
            .saturating_div(2);
        let binds = filter_binds.saturating_add(keyset).saturating_add(2);
        if binds > MAX_BINDS {
            return Err(InvalidQuery::TooManyBinds);
        }
        Ok(binds)
    }
}
