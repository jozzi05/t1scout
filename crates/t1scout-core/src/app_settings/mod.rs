//! App settings (ADR 0006 §2, #131): the domain types and the service that writes and reads them.
//!
//! The service works in the caller's `BEGIN IMMEDIATE` transaction and never commits (ADR 0006 §1). A write request
//! reserves one block of change stamps, one stamp per written row (ADR 0006 §6), and writes its rows in at most one
//! INSERT and one UPDATE (no chunk loop).

mod repo;

use std::collections::HashMap;

use sqlx::SqliteConnection;

use crate::change_feed::{ChangeEvent, Collection, Op};
use crate::clock::{DriftWarner, TickError, tick};
use crate::db::WriteTx;
use crate::id::CoreId;
use crate::time::EpochMillis;
#[cfg(debug_assertions)]
use crate::write::all_unique;
use crate::write::tick_count;

pub use crate::row::Validity;

/// Rows per write request. Imports and PUT bring a handful of documents; 1 000 stays under
/// [`WRITE_BINDS_PER_STATEMENT`](crate::db::WRITE_BINDS_PER_STATEMENT) / 5 insert binds.
pub const MAX_WRITE_APP_SETTINGS: usize = 1_000;

/// Insert binds per row: id, modified_at, server_created_at, deleted_at, app_key.
const INSERT_BINDS_PER_ROW: usize = 5;
/// Replace binds per row: id, stamp, deleted flag, app_key.
const REPLACE_BINDS_PER_ROW: usize = 4;
/// Soft-delete binds per row: id, stamp.
const SOFT_DELETE_BINDS_PER_ROW: usize = 2;

const _: () = {
    assert!(MAX_WRITE_APP_SETTINGS * INSERT_BINDS_PER_ROW <= crate::db::WRITE_BINDS_PER_STATEMENT);
    assert!(MAX_WRITE_APP_SETTINGS * REPLACE_BINDS_PER_ROW <= crate::db::WRITE_BINDS_PER_STATEMENT);
    assert!(
        MAX_WRITE_APP_SETTINGS * SOFT_DELETE_BINDS_PER_ROW <= crate::db::WRITE_BINDS_PER_STATEMENT
    );
    assert!(MAX_WRITE_APP_SETTINGS <= crate::clock::MAX_STAMPS_PER_TICK as usize);
};

/// Maximum Unicode scalar values in an [`AppKey`].
pub const APP_KEY_MAX: usize = 1_024;

/// Non-empty, at most 1 024 Unicode scalar values. Errors name the reason, never the value.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AppKey(String);

impl AppKey {
    pub fn new(s: String) -> Result<Self, AppKeyError> {
        if s.is_empty() {
            return Err(AppKeyError::Empty);
        }
        // A string of at most MAX bytes has at most MAX characters; count only longer ones.
        if s.len() <= APP_KEY_MAX || s.chars().count() <= APP_KEY_MAX {
            Ok(Self(s))
        } else {
            Err(AppKeyError::TooLong { max: APP_KEY_MAX })
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Why [`AppKey::new`] rejected a value. The value is never included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AppKeyError {
    #[error("app key is empty")]
    Empty,
    #[error("app key is longer than {max} characters")]
    TooLong { max: usize },
}

/// Every modelled column except bookkeeping: a full row (insert, replace, read).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSettingsValues {
    pub app_key: AppKey,
}

/// One row written by a request. Ids are distinct within a request (the caller folds duplicates).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppSettingsWrite {
    /// `modified_at = server_created_at = stamp`; `Deleted` → `deleted_at = stamp`.
    Insert {
        id: CoreId,
        values: AppSettingsValues,
        validity: Validity,
    },
    /// Every value column set from `values`; `modified_at = stamp`; `server_created_at` kept;
    /// `Valid` → `deleted_at` NULL; `Deleted` → `coalesce(deleted_at, stamp)`.
    /// PUT passes the stored key (the identifier is immutable, v3-doc-071); import may set it.
    Replace {
        id: CoreId,
        values: AppSettingsValues,
        validity: Validity,
    },
}

/// Per written row, in slice order. Inserts: `server_created_at = Some(stamp)`. Replaces: the stored value
/// (NULL stays NULL). Mapped from `RETURNING id, server_created_at` by id: RETURNING order is unspecified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppSettingsWritten {
    pub stamp: EpochMillis,
    pub server_created_at: Option<EpochMillis>,
}

/// A stored app-settings row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSettings {
    pub id: CoreId,
    pub modified_at: Option<EpochMillis>,
    pub server_created_at: Option<EpochMillis>,
    pub deleted_at: Option<EpochMillis>,
    pub values: AppSettingsValues,
}

/// Why an app-settings write or read failed. Every variant is a 500 for the caller. Log at `error` with the
/// variant name only, never values, ids or document content.
#[derive(Debug, thiserror::Error)]
pub enum AppSettingsError {
    #[error("more than {MAX_WRITE_APP_SETTINGS} app settings in one write")]
    TooMany,
    /// The UPDATE matched fewer rows than asked.
    #[error("an app setting to replace or delete does not exist")]
    Missing,
    #[error("change clock exhausted: stamps must stay below 10000-01-01")]
    ClockExhausted,
    #[error("app settings storage failed")]
    Db(#[source] sqlx::Error),
}

impl From<TickError> for AppSettingsError {
    fn from(err: TickError) -> Self {
        match err {
            TickError::Exhausted => Self::ClockExhausted,
            TickError::TooMany { .. } => Self::TooMany,
            TickError::Db(err) => Self::Db(err),
        }
    }
}

#[cfg(debug_assertions)]
fn write_id(write: &AppSettingsWrite) -> CoreId {
    match write {
        AppSettingsWrite::Insert { id, .. } | AppSettingsWrite::Replace { id, .. } => *id,
    }
}

/// Writes `writes` in the caller's open [`WriteTx`]; never commits. One clock tick for all rows:
/// row i gets stamp `first + i`. At most one INSERT and one UPDATE. Empty → `Ok(vec![])` with no SQL. More than
/// [`MAX_WRITE_APP_SETTINGS`] → `TooMany` before any SQL. Returns one [`AppSettingsWritten`] per write, in slice
/// order. Records one Create or Update event per row after the replace count matches.
/// `warner` gets the drift check of the tick; pass the process-wide one.
pub async fn write(
    tx: &mut WriteTx,
    now: EpochMillis,
    warner: &DriftWarner,
    writes: &[AppSettingsWrite],
) -> Result<Vec<AppSettingsWritten>, AppSettingsError> {
    if writes.is_empty() {
        return Ok(Vec::new());
    }
    if writes.len() > MAX_WRITE_APP_SETTINGS {
        return Err(AppSettingsError::TooMany);
    }
    #[cfg(debug_assertions)]
    debug_assert!(
        all_unique(writes.iter().map(write_id)),
        "write ids must be unique within a write"
    );
    let stamps: Vec<EpochMillis> = tick(
        tx,
        now,
        tick_count(writes.len()).ok_or(AppSettingsError::TooMany)?,
        warner,
    )
    .await?
    .iter()
    .collect();
    // #161: one audit entry per request (collection app_settings, operation, count) in this transaction.
    repo::insert(tx, writes, &stamps)
        .await
        .map_err(AppSettingsError::Db)?;
    let replace_count = writes
        .iter()
        .filter(|write| matches!(write, AppSettingsWrite::Replace { .. }))
        .count();
    let returned = repo::replace(tx, writes, &stamps)
        .await
        .map_err(AppSettingsError::Db)?;
    if returned.len() != replace_count {
        return Err(AppSettingsError::Missing);
    }
    let created: HashMap<CoreId, _> = returned.into_iter().collect();
    let mut written = Vec::with_capacity(writes.len());
    for (write, stamp) in writes.iter().zip(&stamps) {
        let (op, id, server_created_at) = match write {
            AppSettingsWrite::Insert { id, .. } => (Op::Create, *id, Some(*stamp)),
            AppSettingsWrite::Replace { id, .. } => (
                Op::Update,
                *id,
                *created.get(id).ok_or(AppSettingsError::Missing)?,
            ),
        };
        written.push(AppSettingsWritten {
            stamp: *stamp,
            server_created_at,
        });
        tx.record(ChangeEvent {
            collection: Collection::AppSettings,
            op,
            id,
            srv_modified: Some(*stamp),
        });
    }
    Ok(written)
}

/// One row by core id, soft-deleted included. A primary key lookup. Unknown → `None`.
pub async fn get(
    conn: &mut SqliteConnection,
    id: CoreId,
) -> Result<Option<AppSettings>, AppSettingsError> {
    repo::get(conn, id).await.map_err(AppSettingsError::Db)
}

/// Soft delete: one tick; `modified_at = stamp`, `deleted_at = coalesce(deleted_at, stamp)`. Distinct ids; any
/// unknown id → `Missing`. Returns the stamps in `ids` order. Empty → `Ok(vec![])` with no SQL. More than
/// [`MAX_WRITE_APP_SETTINGS`] → `TooMany` before the tick.
/// `warner` gets the drift check of the tick; pass the process-wide one.
pub async fn soft_delete(
    tx: &mut WriteTx,
    now: EpochMillis,
    warner: &DriftWarner,
    ids: &[CoreId],
) -> Result<Vec<EpochMillis>, AppSettingsError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    if ids.len() > MAX_WRITE_APP_SETTINGS {
        return Err(AppSettingsError::TooMany);
    }
    #[cfg(debug_assertions)]
    debug_assert!(
        all_unique(ids),
        "soft_delete ids must be unique within a call"
    );
    let stamps: Vec<EpochMillis> = tick(
        tx,
        now,
        tick_count(ids.len()).ok_or(AppSettingsError::TooMany)?,
        warner,
    )
    .await?
    .iter()
    .collect();
    // #161: one audit entry per request (collection app_settings, operation, count) in this transaction.
    let affected = repo::soft_delete(tx, ids, &stamps)
        .await
        .map_err(AppSettingsError::Db)?;
    if usize::try_from(affected).ok() != Some(ids.len()) {
        return Err(AppSettingsError::Missing);
    }
    for (id, stamp) in ids.iter().zip(&stamps) {
        tx.record(ChangeEvent {
            collection: Collection::AppSettings,
            op: Op::Delete,
            id: *id,
            srv_modified: Some(*stamp),
        });
    }
    Ok(stamps)
}

/// Hard delete: removes the rows (`ns_app_settings` cascades). Returns the count; no tick.
/// Records one Delete event per deleted row; `srv_modified` is the last stored `modified_at` from `RETURNING`.
/// Empty → `0` with no SQL. Unknown ids skipped.
pub async fn delete(tx: &mut WriteTx, ids: &[CoreId]) -> Result<u64, AppSettingsError> {
    if ids.is_empty() {
        return Ok(0);
    }
    // #161: one audit entry per request (collection app_settings, operation, count) in this transaction.
    let deleted = repo::delete(tx, ids).await.map_err(AppSettingsError::Db)?;
    for (id, srv_modified) in &deleted {
        tx.record(ChangeEvent {
            collection: Collection::AppSettings,
            op: Op::Delete,
            id: *id,
            srv_modified: *srv_modified,
        });
    }
    Ok(u64::try_from(deleted.len()).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests;
