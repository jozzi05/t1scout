//! Shared row encoding and decoding for core collection tables.

use std::fmt::Write;

use sqlx::Row;
use sqlx::Sqlite;
use sqlx::query_builder::Separated;
use sqlx::sqlite::SqliteRow;

use crate::id::CoreId;
use crate::number::FiniteF64;
use crate::time::EpochMillis;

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

pub(crate) fn instant(
    row: &SqliteRow,
    col: &'static str,
) -> Result<Option<EpochMillis>, sqlx::Error> {
    Ok(row.try_get::<Option<i64>, _>(col)?.map(EpochMillis::new))
}

pub(crate) fn finite(row: &SqliteRow, col: &'static str) -> Result<Option<FiniteF64>, sqlx::Error> {
    row.try_get::<Option<f64>, _>(col)?
        .map(|f| FiniteF64::try_from(f).map_err(decode))
        .transpose()
}

pub(crate) fn core_id(row: &SqliteRow, col: &'static str) -> Result<CoreId, sqlx::Error> {
    let id: Vec<u8> = row.try_get(col)?;
    let id = <[u8; 16]>::try_from(id).map_err(|_| decode(BadColumn(col)))?;
    Ok(CoreId::from_bytes(id))
}

/// JSON array of lowercase hex ids for a `json_each` bind (`get_many`, delete-by-id, child inserts).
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
