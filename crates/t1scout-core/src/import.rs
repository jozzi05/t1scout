//! What the migration import needs from the core: the source stamps of imported rows (mig-id-011, mig-id-012,
//! mig-doc-002, mig-doc-003) and a change clock that continues above them (mig-doc-007).
//!
//! The collection services write imported rows as any other write, with a fresh stamp from [`crate::clock::tick`].
//! [`restamp`] then sets the three bookkeeping columns from the source, in the same transaction, so no reader ever
//! sees the intermediate stamp. It only accepts rows this transaction inserted or updated, so it can finish an import
//! write but not restamp any other stored row. The core knows nothing about Nightscout documents; it only learns
//! "a row written in this transaction gets these three values".

use std::collections::{HashMap, HashSet};

use sqlx::{QueryBuilder, Sqlite, SqliteConnection};

use crate::change_feed::{Collection, Op};
use crate::clock::{self, DriftWarner, MAX_STAMPS_PER_TICK};
use crate::db::{WRITE_BINDS_PER_STATEMENT, WriteTx, build_batch_query, build_batch_query_as};
use crate::id::{CoreId, ids_json};
use crate::time::EpochMillis;
use crate::write::all_unique;

/// Where an import run reads from. Storage token in the audit target (`run <id> <source>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportSource {
    /// A Nightscout server over its API (#204).
    Api,
    /// A file of v1 JSON documents (#205).
    V1Json,
    /// A `mongoexport` file (#205).
    MongoExport,
    /// A MongoDB database (#206).
    MongoDb,
}

impl ImportSource {
    /// Storage token.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Api => "api",
            Self::V1Json => "v1_json",
            Self::MongoExport => "mongoexport",
            Self::MongoDb => "mongodb",
        }
    }

    /// The source of a stored token written by [`Self::as_str`]; `None` for any other text.
    pub fn from_stored(token: &str) -> Option<Self> {
        [Self::Api, Self::V1Json, Self::MongoExport, Self::MongoDb]
            .into_iter()
            .find(|source| source.as_str() == token)
    }
}

/// `modified_at` of one imported row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportModified {
    /// Keep the stamp the write in this transaction just gave the row (re-runs and sync, mig-id-012).
    Keep,
    /// The source `srvModified`; `None` when the source had none (first run, mig-id-011, mig-doc-002).
    Set(Option<EpochMillis>),
}

/// The bookkeeping columns of one row written earlier in the same transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportStamp {
    pub id: CoreId,
    pub modified_at: ImportModified,
    /// Source `srvCreated`; `None` stores NULL.
    pub server_created_at: Option<EpochMillis>,
    /// `Some` soft-deletes the row at that instant (mig-doc-003); `None` stores NULL.
    pub deleted_at: Option<EpochMillis>,
}

/// Most rows one [`restamp`] takes: the largest write a collection service makes in one transaction.
pub const MAX_RESTAMP_ROWS: usize = MAX_STAMPS_PER_TICK as usize;

/// Exclusive upper bound of an imported `modified_at`: 2100-01-01T00:00:00Z.
///
/// The clock is raised to the largest imported stamp and never goes back, and [`crate::clock::tick`] fails once the
/// cursor nears [`EpochMillis::HTTP_DATE_LIMIT`], so one absurd source `srvModified` would stop every later write for
/// good. A fixed instant, not relative to `now`, so a host with a wrong clock does not drop valid stamps.
pub const MAX_IMPORTED_STAMP: EpochMillis = EpochMillis::new(4_102_444_800_000);

/// Binds per row of the restamp statement: id, keep, modified, created, deleted.
const RESTAMP_BINDS_PER_ROW: usize = 5;
const RESTAMP_ROWS_PER_CHUNK: usize = WRITE_BINDS_PER_STATEMENT / RESTAMP_BINDS_PER_ROW;

/// Ids per [`modified_at`] statement. The list is one JSON bind, so this only bounds the statement's size.
const MODIFIED_AT_IDS_PER_STATEMENT: usize = WRITE_BINDS_PER_STATEMENT;

/// Why [`restamp`] failed. Every variant is a caller bug or a database failure (500), never a client error; the
/// caller rolls the transaction back.
#[derive(Debug, thiserror::Error)]
pub enum ImportStampError {
    #[error("more than {MAX_RESTAMP_ROWS} rows in one restamp")]
    TooMany,
    #[error("a row is listed twice in one restamp")]
    DuplicateId,
    #[error("an import stamp is out of range")]
    OutOfRange,
    #[error("a row to restamp was not written in this transaction")]
    NotWrittenHere,
    #[error("a row to restamp does not exist")]
    Missing,
    #[error("import stamp storage failed")]
    Db(#[source] sqlx::Error),
}

fn in_range(value: Option<EpochMillis>, limit: EpochMillis) -> bool {
    value.is_none_or(|v| (0..limit.get()).contains(&v.get()))
}

fn stamp_in_range(stamp: &ImportStamp) -> bool {
    let modified = match stamp.modified_at {
        ImportModified::Keep => true,
        ImportModified::Set(value) => in_range(value, MAX_IMPORTED_STAMP),
    };
    modified
        && in_range(stamp.server_created_at, EpochMillis::HTTP_DATE_LIMIT)
        && in_range(stamp.deleted_at, EpochMillis::HTTP_DATE_LIMIT)
}

/// Builds one restamp chunk: `UPDATE … FROM (VALUES …)`, the shape of the entries patch. `IN (SELECT column1 FROM v)`
/// lets SQLite search the primary key whatever `sqlite_stat1` says. Production and EXPLAIN tests share this.
pub(crate) fn restamp_query(collection: Collection, chunk: &[ImportStamp]) -> QueryBuilder<Sqlite> {
    let table = collection.table();
    let mut query = QueryBuilder::<Sqlite>::new("WITH v AS MATERIALIZED (");
    query.push_values(chunk, |mut row, stamp| {
        let (keep, modified) = match stamp.modified_at {
            ImportModified::Keep => (true, None),
            ImportModified::Set(value) => (false, value),
        };
        row.push_bind(stamp.id.as_bytes().to_vec());
        row.push_bind(keep);
        row.push_bind(modified.map(EpochMillis::get));
        row.push_bind(stamp.server_created_at.map(EpochMillis::get));
        row.push_bind(stamp.deleted_at.map(EpochMillis::get));
    });
    query.push(format!(
        ") UPDATE {table} SET \
         modified_at = CASE WHEN v.column2 THEN {table}.modified_at ELSE v.column3 END, \
         server_created_at = v.column4, deleted_at = v.column5 \
         FROM v WHERE {table}.id = v.column1 AND {table}.id IN (SELECT column1 FROM v)"
    ));
    query
}

/// Sets `modified_at`, `server_created_at` and `deleted_at` of rows the caller wrote **in this transaction** through
/// the collection's `write`, raises the change clock to the largest `Set(Some(_))` stamp, and rewrites the stamp of
/// those rows' pending change events (`None` for NULL). `Keep` rows keep their event stamp. A row given a
/// `deleted_at` is soft-deleted, so its pending event becomes [`Op::Delete`]; a second `restamp` of that id in the same
/// transaction is then `NotWrittenHere`. Never commits.
///
/// Every check runs before any SQL: at most [`MAX_RESTAMP_ROWS`] rows (`TooMany`), no id twice (`DuplicateId`), a
/// `Set(Some(_))` in `0..MAX_IMPORTED_STAMP` and the other two in `0..HTTP_DATE_LIMIT` (`OutOfRange`), and a pending
/// Create or Update event of `collection` for each id (`NotWrittenHere`). An empty slice runs no SQL.
pub async fn restamp(
    tx: &mut WriteTx,
    now: EpochMillis,
    warner: &DriftWarner,
    collection: Collection,
    stamps: &[ImportStamp],
) -> Result<(), ImportStampError> {
    if stamps.is_empty() {
        return Ok(());
    }
    if stamps.len() > MAX_RESTAMP_ROWS {
        return Err(ImportStampError::TooMany);
    }
    if !all_unique(stamps.iter().map(|stamp| stamp.id)) {
        return Err(ImportStampError::DuplicateId);
    }
    if !stamps.iter().all(stamp_in_range) {
        return Err(ImportStampError::OutOfRange);
    }
    let written: HashSet<CoreId> = tx
        .pending_mut()
        .iter()
        .filter(|event| {
            event.collection == collection && matches!(event.op, Op::Create | Op::Update)
        })
        .map(|event| event.id)
        .collect();
    if !stamps.iter().all(|stamp| written.contains(&stamp.id)) {
        return Err(ImportStampError::NotWrittenHere);
    }

    let mut affected: u64 = 0;
    for chunk in stamps.chunks(RESTAMP_ROWS_PER_CHUNK) {
        let mut query = restamp_query(collection, chunk);
        affected += build_batch_query(&mut query, chunk.len(), RESTAMP_ROWS_PER_CHUNK)
            .execute(&mut **tx)
            .await
            .map_err(ImportStampError::Db)?
            .rows_affected();
    }
    if usize::try_from(affected).ok() != Some(stamps.len()) {
        return Err(ImportStampError::Missing);
    }

    let raise = stamps
        .iter()
        .filter_map(|stamp| match stamp.modified_at {
            ImportModified::Set(value) => value,
            ImportModified::Keep => None,
        })
        .max();
    if let Some(raise) = raise {
        clock::raise_to(tx, now, raise, warner)
            .await
            .map_err(ImportStampError::Db)?;
    }

    let by_id: HashMap<CoreId, &ImportStamp> =
        stamps.iter().map(|stamp| (stamp.id, stamp)).collect();
    for event in tx.pending_mut() {
        if event.collection == collection
            && matches!(event.op, Op::Create | Op::Update)
            && let Some(stamp) = by_id.get(&event.id)
        {
            if let ImportModified::Set(value) = stamp.modified_at {
                event.srv_modified = value;
            }
            if stamp.deleted_at.is_some() {
                event.op = Op::Delete;
            }
        }
    }
    Ok(())
}

/// Builds one [`modified_at`] statement. Production and EXPLAIN tests share this.
pub(crate) fn modified_at_query(collection: Collection, ids: &[CoreId]) -> QueryBuilder<Sqlite> {
    let table = collection.table();
    let mut query = QueryBuilder::<Sqlite>::new(format!(
        "SELECT id, modified_at FROM {table} WHERE id IN (SELECT unhex(value) FROM json_each("
    ));
    query.push_bind(ids_json(ids));
    query.push("))");
    query
}

/// `modified_at` of the given rows, soft-deleted included; unknown ids are absent from the answer, in no particular
/// order. One statement per 8 192 ids.
pub async fn modified_at(
    conn: &mut SqliteConnection,
    collection: Collection,
    ids: &[CoreId],
) -> Result<Vec<(CoreId, Option<EpochMillis>)>, sqlx::Error> {
    let mut found = Vec::with_capacity(ids.len());
    for chunk in ids.chunks(MODIFIED_AT_IDS_PER_STATEMENT) {
        let mut query = modified_at_query(collection, chunk);
        // One bind whatever the chunk length: the SQL text is the same, so it is always cached.
        let rows = build_batch_query_as::<(CoreId, Option<EpochMillis>)>(&mut query, 1, 1)
            .fetch_all(&mut *conn)
            .await?;
        found.extend(rows);
    }
    Ok(found)
}

#[cfg(test)]
mod tests;
