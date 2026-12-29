//! Nightscout food storage primitives (#130): `ns_food` lookups and transaction-scoped insert / replace.
//!
//! The Nightscout layer runs SQL only on `ns_food` and reaches `food` through `t1scout_core::food`
//! (ADR 0006 §1). Writes run in the caller's `WriteTx` (`BEGIN IMMEDIATE`, change-feed events sent after
//! commit). Callers of a read hold a transaction
//! (deferred `BEGIN` for reads, `BEGIN IMMEDIATE` for writes) so the ns row and the core row are one
//! snapshot. These primitives never open or commit a transaction.
//!
//! A later `FoodStore` (#149 / #150) wraps these steps in the same pattern as `SettingsStore`:
//! `find_identifying` / `find_one` → `food::get_many` → `insert` / `replace`. Caps and `Extra::check`
//! run before the write lock. Search uses [`query::FOOD_FIELDS`] and [`query::FOOD_V3_DEFAULT_SORT`].
//! This slice does not ship HTTP, status codes, or identifier computation.
//!
//! A composed v3 POST is at most 8 statements, constant per request: `BEGIN`, 1 identifying lookup
//! for (a)+(b), then at most 1 core fallback lookup + 1 ns-by-PK, then 1 core `get_many` for the
//! stored row, 1 tick, 1 core write, 1 ns write, `COMMIT`.

mod doc;
mod plan;
mod query;
mod sql;

use sqlx::SqliteConnection;
use t1scout_core::clock::DriftWarner;
use t1scout_core::db::WriteTx;
use t1scout_core::food::{self as core, Food, FoodError, FoodWrite};
use t1scout_core::id::CoreId;
use t1scout_core::text::BoundedText;
use t1scout_core::time::{DocInstant, EpochMillis};

use crate::doc::NsId;
use crate::ids::ns_id_lookup_key;

pub(crate) use doc::{FoodDoc, FoodWrittenNs, IdentifyingFood, StoredFood};

/// Errors of the Nightscout food primitives. Messages never include values, ids, or health data.
/// CHECK failures are bugs (500). `DuplicateId` is later 500 `Database error` (v3-doc-013).
#[derive(Debug, thiserror::Error)]
pub(crate) enum NsFoodError {
    #[error(transparent)]
    Core(#[from] FoodError),
    /// Later 500 `Database error`. v3-doc-013.
    #[error("an _id is already used")]
    DuplicateId,
    /// 500. A constraint error here is a bug: every CHECK is enforced in Rust first.
    #[error("food storage failed")]
    Db(#[source] sqlx::Error),
    #[error("an ns food row to replace or read is missing")]
    MissingNsRow,
    /// Unreachable decode or mapping invariant.
    #[error("food write invariant failed")]
    Internal,
}

impl From<sqlx::Error> for NsFoodError {
    fn from(err: sqlx::Error) -> Self {
        Self::Db(err)
    }
}

fn ns_write<'a>(food_id: CoreId, ns_id: &'a NsId, doc: &'a FoodDoc) -> sql::NsWrite<'a> {
    sql::NsWrite {
        food_id,
        ns_id,
        identifier: doc.identifier.as_ref().map(BoundedText::as_str),
        date_at: doc.date_at.map(|at| at.get().get()),
        app: doc.app.as_ref().map(BoundedText::as_str),
        subject: doc.subject.as_ref().map(BoundedText::as_str),
        modified_by: doc.modified_by.as_ref().map(BoundedText::as_str),
        is_read_only: doc.is_read_only,
        read_only: doc.read_only,
        readonly: doc.readonly,
        extra: doc.extra.as_text(),
    }
}

async fn core_row(conn: &mut SqliteConnection, id: CoreId) -> Result<Food, NsFoodError> {
    let mut rows = core::get_many(conn, &[id]).await?;
    rows.pop().ok_or(NsFoodError::Core(FoodError::Missing))
}

fn identifying_food(ns: sql::IdentifyingRow, core: Food) -> IdentifyingFood {
    IdentifyingFood {
        core,
        food_id: ns.food_id,
        ns_id: ns.ns_id,
        identifier: ns.identifier,
        date_at: ns.date_at,
        app: ns.app,
        subject: ns.subject,
        modified_by: ns.modified_by,
        is_read_only: ns.is_read_only,
        read_only: ns.read_only,
        readonly: ns.readonly,
        date: ns.date,
        utc_offset: ns.utc_offset,
        event_type: ns.event_type,
        device: ns.device,
        extra_app: ns.extra_app,
        extra_subject: ns.extra_subject,
        extra_modified_by: ns.extra_modified_by,
    }
}

/// `filterForOne`: `identifier = ident` OR `ns_id_match = fold(ident)`, whatever the stored identifier.
/// Read and DELETE only. Soft-deleted included. Winner in SQL. Loads whole `extra` (read path).
/// Empty identifier → `Ok(None)` with no SQL.
///
/// Caller holds a transaction (deferred `BEGIN` for reads, `BEGIN IMMEDIATE` for writes).
/// Cost: 1 ns SELECT + 1 `food::get_many`.
pub(crate) async fn find_one(
    conn: &mut SqliteConnection,
    ident: &str,
) -> Result<Option<StoredFood>, NsFoodError> {
    if ident.is_empty() {
        return Ok(None);
    }
    let key = ns_id_lookup_key(ident);
    let Some(ns) = sql::find_one(conn, ident, key.as_ref()).await? else {
        return Ok(None);
    };
    let core = core_row(conn, ns.food_id).await?;
    Ok(Some(StoredFood {
        core,
        ns_id: ns.ns.ns_id,
        identifier: ns.ns.identifier,
        date_at: ns.ns.date_at,
        app: ns.ns.app,
        subject: ns.ns.subject,
        modified_by: ns.ns.modified_by,
        is_read_only: ns.ns.is_read_only,
        read_only: ns.ns.read_only,
        readonly: ns.ns.readonly,
        extra: ns.ns.extra,
    }))
}

/// `identifyingFilter`: `identifier = ident` OR (`+identifier IS NULL` AND `ns_id_match = fold(ident)`).
/// PUT, PATCH, and the (a)+(b) arms of POST dedup. Soft-deleted included. Winner in SQL.
/// Selects extra JSON paths; does not load the whole extra document.
/// Empty identifier → `Ok(None)` with no SQL.
///
/// Caller holds a transaction (deferred `BEGIN` for reads, `BEGIN IMMEDIATE` for writes).
/// Cost: 1 ns SELECT + 1 `food::get_many`.
pub(crate) async fn find_identifying(
    conn: &mut SqliteConnection,
    ident: &str,
) -> Result<Option<IdentifyingFood>, NsFoodError> {
    if ident.is_empty() {
        return Ok(None);
    }
    let key = ns_id_lookup_key(ident);
    let Some(ns) = sql::identifying_lookup(conn, ident, key.as_ref()).await? else {
        return Ok(None);
    };
    let core = core_row(conn, ns.food_id).await?;
    Ok(Some(identifying_food(ns, core)))
}

/// v3-doc-004 (a)(b)(c). Identifying lookup for (a)+(b). `fallback_created_at`: `Some(instant)` when
/// both env flags allow fallback and the posted doc has `created_at`; `None` otherwise (caller passes
/// `None` when either flag is off, including `API3_CREATED_AT_FALLBACK_ENABLED` off → no `created_at`,
/// v3-common-060).
///
/// If (a) hit, that identifying winner is the dedup target. If (a) missed, (b) and (c) are compared
/// (`id_kind ASC`, `ns_id DESC`); (c) is not skipped when (b) hit. Fallback compares instants (KD-79).
/// The caller always passes a computed, non-empty identifier, so the fallback is never skipped in
/// practice. Empty identifier → `Ok(None)` with no SQL.
///
/// Caller holds `BEGIN IMMEDIATE`.
/// Cost: 1 identifying SELECT; if (a) miss and fallback on: +1 `find_occurred_at` + 1 ns-by-PK;
/// then 1 `get_many` if a winner.
pub(crate) async fn find_dedup_target(
    conn: &mut SqliteConnection,
    posted_identifier: &str,
    fallback_created_at: Option<DocInstant>,
) -> Result<Option<IdentifyingFood>, NsFoodError> {
    if posted_identifier.is_empty() {
        return Ok(None);
    }
    let key = ns_id_lookup_key(posted_identifier);
    let identifying = sql::identifying_lookup(conn, posted_identifier, key.as_ref()).await?;
    match identifying {
        Some(hit) if hit.identifier.as_deref() == Some(posted_identifier) => {
            let core = core_row(conn, hit.food_id).await?;
            Ok(Some(identifying_food(hit, core)))
        }
        identifying => {
            let mut candidates = Vec::new();
            if let Some(hit) = identifying {
                candidates.push(hit);
            }
            if let Some(at) = fallback_created_at {
                let ids = core::find_occurred_at(conn, at).await?;
                candidates.extend(sql::fallback_ns(conn, &ids).await?);
            }
            let Some(hit) = plan::winner(candidates) else {
                return Ok(None);
            };
            let core = core_row(conn, hit.food_id).await?;
            Ok(Some(identifying_food(hit, core)))
        }
    }
}

/// Insert core row + `ns_food` row. `ns_id` from the caller: client `_id` as given (v3-doc-011),
/// or a generated ObjectId when the client sent none. Duplicate `ns_id_match` → `DuplicateId`
/// (v3-doc-013) via [`crate::sql::is_unique_violation`].
/// `doc` is already-checked `Extra` and already-capped text.
///
/// Runs in the caller's [`WriteTx`]; never commits. Cost: 1 tick + 1 core write + 1 ns write.
pub(crate) async fn insert(
    tx: &mut WriteTx,
    now: EpochMillis,
    warner: &DriftWarner,
    core_id: CoreId,
    ns_id: NsId,
    doc: &FoodDoc,
) -> Result<FoodWrittenNs, NsFoodError> {
    let writes = [FoodWrite::Insert {
        id: core_id,
        values: doc.values.clone(),
        validity: doc.validity,
    }];
    let written = core::write(tx, now, warner, &writes).await?;
    let stamp = written
        .first()
        .map(|w| w.stamp)
        .ok_or(NsFoodError::Internal)?;
    let server_created_at = written.first().and_then(|w| w.server_created_at);
    let row = ns_write(core_id, &ns_id, doc);
    if let Err(err) = sql::insert_rows(tx, std::slice::from_ref(&row)).await {
        if crate::sql::is_unique_violation(&err) {
            return Err(NsFoodError::DuplicateId);
        }
        return Err(err.into());
    }
    // #161: one audit entry per request (collection food, operation insert, count) in this transaction.
    Ok(FoodWrittenNs {
        core_id,
        ns_id,
        stamp,
        server_created_at,
    })
}

/// Whole-document replace of the stored target. Keeps `ns_id` / `id_kind` and core `server_created_at`.
/// Core `Replace` sets every value column (absent → NULL) and `deleted_at` from validity (re-post of a
/// soft-deleted row restores it, v3-doc-022). `identifier` comes from the posted doc.
///
/// Runs in the caller's [`WriteTx`]; never commits. Cost: 1 tick + 1 core write + 1 ns write.
pub(crate) async fn replace(
    tx: &mut WriteTx,
    now: EpochMillis,
    warner: &DriftWarner,
    target: &IdentifyingFood,
    doc: &FoodDoc,
) -> Result<FoodWrittenNs, NsFoodError> {
    let writes = [FoodWrite::Replace {
        id: target.food_id,
        values: doc.values.clone(),
        validity: doc.validity,
    }];
    let written = core::write(tx, now, warner, &writes).await?;
    let stamp = written
        .first()
        .map(|w| w.stamp)
        .ok_or(NsFoodError::Internal)?;
    let server_created_at = written.first().and_then(|w| w.server_created_at);
    let row = ns_write(target.food_id, &target.ns_id, doc);
    let affected = sql::replace_rows(tx, std::slice::from_ref(&row)).await?;
    if affected != 1 {
        return Err(NsFoodError::MissingNsRow);
    }
    // #161: one audit entry per request (collection food, operation replace, count) in this transaction.
    Ok(FoodWrittenNs {
        core_id: target.food_id,
        ns_id: target.ns_id.clone(),
        stamp,
        server_created_at,
    })
}

#[cfg(test)]
pub(crate) use sql::{
    FALLBACK_NS_SQL, FIND_ONE_SQL, IDENTIFYING_LOOKUP_SQL, build_replace_query,
    replace_rows_per_chunk,
};

#[cfg(test)]
mod query_tests;
#[cfg(test)]
mod tests;
