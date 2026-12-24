//! Query filter model: allow-listed columns, typed values, caps and validation.
//!
//! SQL rendering and execution are added in a later slice. Parsers call [`Query::validate`] (and
//! [`Pattern::new`]) before any database work.

mod column;
mod filter;

pub use column::{Column, ColumnDef, Field, FieldMap, Shape, ValueType};
pub use filter::{CmpOp, Dir, Filter, Pattern, Query, RegexBudget, SortKey, Value, Visibility};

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
/// Compiled regex program size. SQLite's regex default (10 MiB) is larger, so a pattern accepted
/// here is accepted by SQLite `REGEXP`.
const PATTERN_SIZE_LIMIT: usize = 1 << 20;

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

#[cfg(test)]
mod tests;
