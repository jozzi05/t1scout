//! Shared row encoding and decoding for core collection tables.

use sqlx::Sqlite;
use sqlx::query_builder::Separated;

use crate::number::FiniteF64;

pub(crate) use crate::id::ids_json;

/// Whether a written row is visible (`deleted_at` NULL) or soft-deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Validity {
    Valid,
    Deleted,
}

/// A bound value with its SQLite storage class.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Bind<'a> {
    Int(Option<i64>),
    Real(Option<f64>),
    Text(Option<&'a str>),
}

pub(crate) fn real(v: Option<FiniteF64>) -> Bind<'static> {
    Bind::Real(v.map(FiniteF64::get))
}

pub(crate) fn int(v: Option<i64>) -> Bind<'static> {
    Bind::Int(v)
}

pub(crate) fn push(row: &mut Separated<'_, Sqlite, &'static str>, bind: Bind<'_>) {
    match bind {
        Bind::Int(v) => row.push_bind(v),
        Bind::Real(v) => row.push_bind(v),
        Bind::Text(v) => row.push_bind(v.map(str::to_owned)),
    };
}

pub(crate) fn decode<E: std::error::Error + Send + Sync + 'static>(err: E) -> sqlx::Error {
    sqlx::Error::Decode(Box::new(err))
}

#[derive(Debug, thiserror::Error)]
#[error("unexpected stored value in column {0}")]
pub(crate) struct BadColumn(pub(crate) &'static str);

/// Test helper: the error source of a cell that failed to decode. Panics unless the read failed with
/// `sqlx::Error::ColumnDecode`, the only error a bad stored value may produce.
#[cfg(test)]
pub(crate) fn column_decode_source<T: std::fmt::Debug>(
    read: Result<T, sqlx::Error>,
) -> Box<dyn std::error::Error + Send + Sync> {
    match read {
        Err(sqlx::Error::ColumnDecode { source, .. }) => source,
        other => panic!("expected ColumnDecode, got {other:?}"),
    }
}
