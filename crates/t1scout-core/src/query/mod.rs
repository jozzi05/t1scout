//! Query filter model: allow-listed columns, typed values, caps, validation, SQL execution.
//!
//! Parsers call [`Query::validate`] / [`PageQuery::validate`] (and [`Pattern::new`]) before any
//! database work. [`search`], [`search_page`] and [`count`] validate again, then run one
//! non-persistent statement under a progress-handler deadline. [`delete_by_filter`] commits
//! chunks of at most [`MAX_DELETE_ROWS`] on the pool; [`history_query`] builds the v3 history
//! filter.

use std::time::Duration;

use sqlx::{SqliteConnection, SqlitePool};

use crate::audit::AuditContext;
use crate::change_feed::ChangeFeed;
use crate::db::{CommitError, WriteTx};
use crate::time::EpochMillis;

mod column;
mod filter;
mod page;
pub(crate) mod sql;
mod table;

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use column::{Column, ColumnDef, Field, FieldMap, Shape, ValueType};
pub use filter::{CmpOp, Dir, Filter, Pattern, Query, RegexBudget, SortKey, Value, Visibility};
pub use page::{Cursor, KeyValue, Page, PageQuery};
pub use table::{FieldOf, Join, NoColumn, NoExt, NoRow, QueryExtension, RowOf, Table};

/// Filter leaves per request (ADR 0006 §7; Trio uses about 9).
pub const MAX_FILTER_LEAVES: usize = 32;
/// Filter tree nodes per request (4 × leaves; stops empty `And`/`Or` floods while allowing 32
/// `Not`+leaf pairs).
pub const MAX_FILTER_NODES: usize = 128;
/// Regex conditions per request (~16 ms worst-case compile + bounds scan cost).
pub const MAX_REGEX_LEAVES: usize = 4;
/// `$in` / `|` list length (ADR 0006 §7; xDrip4iOS uses 50).
pub const MAX_LIST_ITEMS: usize = 100;
/// Regex pattern length in characters (ADR 0006 §7).
pub const MAX_PATTERN_CHARS: usize = 256;
/// Bind parameters per client-driven statement (ADR 0006 §7); `LIMIT`/`OFFSET` binds included.
pub const MAX_BINDS: usize = 512;
/// Filter tree depth; the root is depth 1 (ADR 0006 §7).
pub const MAX_FILTER_DEPTH: usize = 8;
/// Sort keys besides the core `id` the engine appends (ADR 0006 §7).
pub const MAX_SORT_KEYS: usize = 8;
/// v3 `limit` upper bound (v3-search-040).
pub const MAX_LIMIT: u32 = 1_000;
/// Rows deleted by one [`delete_where`] call. Nightscout cleanup DELETE (v1-entries-071/072) can
/// match 100k+ rows; an unbounded statement would hit the 10 s budget, roll back, and hold the
/// writer (`busy_timeout` 5 s). The collection service loops until a chunk returns fewer than
/// `max_rows`.
pub const MAX_DELETE_ROWS: u32 = 5_000;
/// Pause after a full [`delete_by_filter`] chunk, before the next `BEGIN IMMEDIATE`.
///
/// Longer than SQLite's 100 ms max busy-handler sleep, so a waiting uploader gets the write lock
/// between chunks. Slows the v1 entries/treatments DELETE routes by 150 ms per full chunk
/// (~3 s per 100 000 rows); acceptable (no request timeout layer, rare admin operation).
pub(crate) const CHUNK_PAUSE: Duration = Duration::from_millis(150);
/// Default per-statement deadline (ADR 0006 §7). SQLite invokes the progress handler between VM
/// opcodes, so a single long opcode (e.g. `SorterSort` of a large temp B-tree) can overshoot the
/// budget by that opcode's time; acceptable at single-user scale.
pub const DEFAULT_STATEMENT_BUDGET: Duration = Duration::from_secs(10);
/// Compiled regex program size. SQLite's regex default (10 MiB) is larger, so a pattern accepted
/// here is accepted by SQLite `REGEXP`.
const PATTERN_SIZE_LIMIT: usize = 1 << 20;
/// SQLite `SQLITE_INTERRUPT` result code (no extended variants; `SqliteError::code()` returns `"9"`).
const SQLITE_INTERRUPT: &str = "9";

/// Client errors; Display messages are static and never contain field names or values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InvalidQuery {
    #[error("unknown or unsupported field")]
    UnknownField,
    #[error("value does not match the field's type")]
    ValueType,
    #[error("operator is not supported on this field")]
    Operator,
    #[error("invalid or unsupported regular expression")]
    Pattern,
    #[error("regular expression is longer than {MAX_PATTERN_CHARS} characters")]
    PatternTooLong,
    #[error("filter has more than {MAX_FILTER_LEAVES} conditions")]
    TooManyLeaves,
    #[error("filter has more than {MAX_FILTER_NODES} nodes")]
    TooManyNodes,
    #[error("filter has more than {MAX_REGEX_LEAVES} regular expressions")]
    TooManyRegexes,
    #[error("list has more than {MAX_LIST_ITEMS} items")]
    ListTooLong,
    #[error("filter nests deeper than {MAX_FILTER_DEPTH} levels")]
    TooDeep,
    #[error("query needs more than {MAX_BINDS} parameters")]
    TooManyBinds,
    #[error("more than {MAX_SORT_KEYS} sort fields")]
    TooManySortKeys,
    #[error("limit must be between 1 and {MAX_LIMIT}")]
    Limit,
    #[error("delete chunk must be between 1 and {MAX_DELETE_ROWS}")]
    DeleteRows,
}

/// Search, count and deadline failures. Invalid queries map to 400; timeout, cursor mismatch and
/// database errors map to 500.
#[derive(Debug, thiserror::Error)]
pub enum QueryError {
    #[error(transparent)]
    Invalid(#[from] InvalidQuery),
    #[error("query timed out")]
    Timeout,
    #[error("query failed")]
    Db(#[source] sqlx::Error),
    #[error("query failed")]
    Cursor,
}

impl From<CommitError> for QueryError {
    fn from(err: CommitError) -> Self {
        Self::Db(err.into_sqlx_error())
    }
}

/// Runs `q` as one `SELECT` and returns matching rows, core plus extension.
pub async fn search<X: QueryExtension>(
    conn: &mut SqliteConnection,
    q: &Query<FieldOf<X>>,
    budget: Duration,
) -> Result<Vec<RowOf<X>>, QueryError> {
    sql::search_rows::<X>(conn, q, budget).await
}

/// Counts rows matching `filter` under `visibility`.
pub async fn count<X: QueryExtension>(
    conn: &mut SqliteConnection,
    filter: &Filter<FieldOf<X>>,
    visibility: Visibility,
    budget: Duration,
) -> Result<u64, QueryError> {
    sql::count_rows::<X>(conn, filter, visibility, budget).await
}

/// Reads one keyset page. Validates `q`, then runs one non-persistent `SELECT` under `budget`.
///
/// Fetches `limit + 1` rows, returns at most `limit`, and sets `next` only when the extra row
/// exists. The cursor is built from the last **returned** row (index `limit - 1`), never from the
/// extra row.
///
/// When `after` is `Some` and `after.keys.len() != q.sort.len()`, or a cursor cell's [`KeyValue`]
/// variant does not match the sort column's [`ColumnDef::ty`] (NULL only on a nullable column),
/// returns [`QueryError::Cursor`] and runs no SQL.
///
/// **Range prefix.** When the leading sort key is `NOT NULL` ([`ColumnDef::nullable`] is
/// `false`; never [`Field::Ext`], which forces `nullable: true`), page 2+ adds `k1 >= ?` (ASC)
/// or `k1 <= ?` (DESC) so SQLite searches the sort index (`SEARCH … (measured_at<?)`). A
/// nullable leading key omits that prefix: the lexicographic `OR` still returns every remaining
/// row exactly once, and the plan may use `MULTI-INDEX OR` plus a temp B-tree. Measured on 196k
/// rows, page size 1000: nullable leading key 5.8 s vs `NOT NULL` key with prefix 1.44 s.
/// Current collection leading keys (`measured_at`, `occurred_at`, `recorded_at`, `created_at`,
/// `valid_from`) are `NOT NULL`.
///
/// When [`PageQuery::residual_leading_sort`] is `true`, those range-prefix and keyset cells on
/// the leading sort column are rendered with unary `+`. The predicates stay residual, so a
/// filter that bounds a different column keeps that column's access path on later pages.
///
/// Pages acquired on separate connections are separate WAL snapshots.
///
/// [`ColumnDef::nullable`]: crate::query::ColumnDef::nullable
/// [`ColumnDef::ty`]: crate::query::ColumnDef::ty
/// [`Field::Ext`]: crate::query::Field::Ext
pub async fn search_page<X: QueryExtension>(
    conn: &mut SqliteConnection,
    q: &PageQuery<FieldOf<X>>,
    after: Option<&Cursor>,
    budget: Duration,
) -> Result<Page<RowOf<X>>, QueryError> {
    sql::search_page_rows::<X>(conn, q, after, budget).await
}

/// Deletes at most `max_rows` core rows matching `filter`, including soft-deleted rows
/// (`v1-query-091`, `v1-entries-072`). Cascades to child and `ns_*` rows (`ON DELETE CASCADE`).
/// Returns the deleted [`crate::id::CoreId`]s sorted ascending (`deletedCount` of one chunk =
/// `ids.len()`).
///
/// Runs **inside the caller's** [`WriteTx`] and never commits. Records one Delete event per
/// deleted row from `RETURNING id, modified_at`. `max_rows` outside `1..=MAX_DELETE_ROWS` is
/// [`InvalidQuery::DeleteRows`]. Filter validation (including the extra `LIMIT` bind) runs
/// before SQL.
///
/// A full delete of a large match set is **not atomic**: the service commits each chunk,
/// matching MongoDB `deleteMany` partial progress.
///
/// [`validate_delete`] checks `max_rows`, the filter, and the extra `LIMIT` bind.
///
/// A filter not served by an index rescans the table per chunk (O(chunks × N)); accepted at
/// single-user scale.
///
/// **Interrupt / autocommit.** `SQLITE_INTERRUPT` (`QueryError::Timeout`) inside an explicit
/// transaction may roll back the whole transaction and leave the connection in autocommit while
/// sqlx still holds a `Transaction`. The same may happen for any [`QueryError::Db`] that SQLite
/// treats as a fatal statement error in that transaction. On any error the caller drops the
/// `WriteTx` (`rollback()` is `Ok`). This issue writes no failure audit: the failed chunk
/// rolls back and leaves no audit row. A statement run on the same connection after the
/// interrupt, still through the stale `WriteTx`, would autocommit; dropping the transaction
/// is required.
pub async fn delete_where<X: QueryExtension>(
    tx: &mut WriteTx,
    filter: &Filter<FieldOf<X>>,
    max_rows: u32,
    budget: Duration,
) -> Result<Vec<crate::id::CoreId>, QueryError> {
    sql::delete_where_rows::<X>(tx, filter, max_rows, budget).await
}

/// Checks a delete-by-filter chunk before SQL: `max_rows` in `1..=MAX_DELETE_ROWS`, the filter,
/// and `filter_binds + 1 <= MAX_BINDS` for the `LIMIT` bind. Returns that bind count.
pub fn validate_delete<C: Column>(
    filter: &Filter<C>,
    max_rows: u32,
) -> Result<usize, InvalidQuery> {
    if !(1..=MAX_DELETE_ROWS).contains(&max_rows) {
        return Err(InvalidQuery::DeleteRows);
    }
    let filter_binds = filter.validate()?;
    let binds = filter_binds.saturating_add(1);
    if binds > MAX_BINDS {
        return Err(InvalidQuery::TooManyBinds);
    }
    Ok(binds)
}

/// Whether a delete-by-filter chunk is the last one: fewer rows than `chunk_rows` means stop
/// with no pause; a full chunk means pause and continue.
fn last_chunk(n: u64, chunk_rows: u32) -> bool {
    n < u64::from(chunk_rows)
}

/// Chunked delete-by-filter. Validates first (no write lock on failure). Each chunk is one
/// [`WriteTx`]: [`delete_where`] (one Delete event per removed row), `COMMIT` (the audit
/// row is written at commit). After a full chunk, sleeps [`CHUNK_PAUSE`] so another writer
/// can take the lock; stops when a chunk returns fewer than `chunk_rows`, with no pause
/// after that final short chunk. On failure logs the variant and `deleted_so_far` (count
/// only) and returns the error. A failed chunk rolls back and publishes nothing. Partial
/// progress matches MongoDB `deleteMany`.
pub async fn delete_by_filter<X: QueryExtension>(
    pool: &SqlitePool,
    feed: ChangeFeed,
    ctx: AuditContext,
    at: EpochMillis,
    filter: &Filter<FieldOf<X>>,
    chunk_rows: u32,
) -> Result<u64, QueryError> {
    validate_delete(filter, chunk_rows)?;
    let mut deleted_so_far = 0_u64;
    loop {
        match delete_one_chunk::<X>(pool, feed.clone(), ctx, at, filter, chunk_rows).await {
            Ok(n) => {
                deleted_so_far = deleted_so_far.saturating_add(n);
                if last_chunk(n, chunk_rows) {
                    return Ok(deleted_so_far);
                }
                tokio::time::sleep(CHUNK_PAUSE).await;
            }
            Err(err) => {
                let code = match &err {
                    QueryError::Db(db) => db.as_database_error().and_then(|e| e.code()),
                    _ => None,
                };
                tracing::error!(
                    collection = <X::Base as Table>::TABLE,
                    variant = delete_failure_variant(&err),
                    code = code.as_deref(),
                    deleted_so_far,
                    "delete-by-filter chunk failed"
                );
                return Err(err);
            }
        }
    }
}

async fn delete_one_chunk<X: QueryExtension>(
    pool: &SqlitePool,
    feed: ChangeFeed,
    ctx: AuditContext,
    at: EpochMillis,
    filter: &Filter<FieldOf<X>>,
    chunk_rows: u32,
) -> Result<u64, QueryError> {
    let mut tx = WriteTx::begin(pool, feed, ctx, at)
        .await
        .map_err(QueryError::Db)?;
    let ids = match delete_where::<X>(&mut tx, filter, chunk_rows, DEFAULT_STATEMENT_BUDGET).await {
        Ok(ids) => ids,
        Err(err) => {
            drop(tx);
            return Err(err);
        }
    };
    let n = u64::try_from(ids.len()).unwrap_or(u64::MAX);
    tx.commit().await.map_err(QueryError::from)?;
    Ok(n)
}

/// History query: `modified_at` present and compared, all rows, oldest stamp first.
/// `limit` outside `1..=MAX_LIMIT` → `InvalidQuery::Limit`. The engine appends `id ASC`.
pub fn history_query<C: Column>(
    modified_at: C,
    since: EpochMillis,
    exclusive: bool,
    limit: u32,
) -> Result<Query<C>, InvalidQuery> {
    if !(1..=MAX_LIMIT).contains(&limit) {
        return Err(InvalidQuery::Limit);
    }
    Ok(Query {
        filter: Filter::And(vec![
            Filter::Exists {
                col: modified_at,
                exists: true,
            },
            Filter::Cmp {
                col: modified_at,
                op: if exclusive { CmpOp::Gt } else { CmpOp::Gte },
                value: Value::Instant(since),
            },
        ]),
        visibility: Visibility::All,
        sort: vec![SortKey {
            col: modified_at,
            dir: Dir::Asc,
        }],
        limit,
        skip: 0,
    })
}

fn sqlite_busy(err: &sqlx::Error) -> bool {
    err.as_database_error()
        .and_then(sqlx::error::DatabaseError::code)
        .and_then(|code| code.parse::<i32>().ok())
        .is_some_and(|code| matches!(code & 0xff, 5 | 6))
}

fn delete_failure_variant(err: &QueryError) -> &'static str {
    match err {
        QueryError::Timeout => "Timeout",
        QueryError::Cursor => "Cursor",
        QueryError::Invalid(_) => "Invalid",
        QueryError::Db(db) if sqlite_busy(db) => "Busy",
        QueryError::Db(_) => "Db",
    }
}

#[cfg(test)]
mod tests;
