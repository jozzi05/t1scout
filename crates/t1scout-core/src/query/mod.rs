//! Query filter model: allow-listed columns, typed values, caps, validation, SQL execution.
//!
//! Parsers call [`Query::validate`] (and [`Pattern::new`]) before any database work. [`search`]
//! and [`count`] validate again, then run one non-persistent statement under a progress-handler
//! deadline.

use std::time::Duration;

use sqlx::SqliteConnection;

mod column;
mod filter;
pub(crate) mod sql;
mod table;

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use column::{Column, ColumnDef, Field, FieldMap, Shape, ValueType};
pub use filter::{CmpOp, Dir, Filter, Pattern, Query, RegexBudget, SortKey, Value, Visibility};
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
}

/// Search, count and deadline failures. Invalid queries map to 400; timeout and database errors
/// map to 500.
#[derive(Debug, thiserror::Error)]
pub enum QueryError {
    #[error(transparent)]
    Invalid(#[from] InvalidQuery),
    #[error("query timed out")]
    Timeout,
    #[error("query failed")]
    Db(#[source] sqlx::Error),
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

#[cfg(test)]
mod tests;
