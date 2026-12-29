//! Shared SQL bind helpers for Nightscout `ns_*` stores.

use std::fmt::Write;

use sqlx::Row;
use sqlx::sqlite::SqliteRow;
use t1scout_core::id::CoreId;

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

/// JSON array of lowercase hex core ids for a `json_each` bind.
pub(crate) fn ids_json(ids: &[CoreId]) -> String {
    let mut out = String::from("[");
    for (i, id) in ids.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('"');
        for b in id.as_bytes() {
            let _ = write!(out, "{b:02x}");
        }
        out.push('"');
    }
    out.push(']');
    out
}

/// Decode a 16-byte BLOB column as a [`CoreId`].
pub(crate) fn core_id(row: &SqliteRow, col: &str) -> Result<CoreId, sqlx::Error> {
    let bytes: Vec<u8> = row.try_get(col)?;
    <[u8; 16]>::try_from(bytes)
        .map(CoreId::from_bytes)
        .map_err(|_| sqlx::Error::ColumnDecode {
            index: col.to_owned(),
            source: "not a 16-byte id".into(),
        })
}
