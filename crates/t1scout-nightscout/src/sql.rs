//! Shared SQL bind helpers for Nightscout `ns_*` stores.

/// Whether `err` is a SQLite UNIQUE constraint failure (`ns_*`.`ns_id_match` and similar).
pub(crate) fn is_unique_violation(err: &sqlx::Error) -> bool {
    err.as_database_error()
        .is_some_and(sqlx::error::DatabaseError::is_unique_violation)
}

/// Column name with an optional query-engine prefix (`""` on the get path, `"ext_"` on query aliases).
pub(crate) fn ns_name(prefix: &str, col: &str) -> String {
    let mut name = String::with_capacity(prefix.len().saturating_add(col.len()));
    name.push_str(prefix);
    name.push_str(col);
    name
}
