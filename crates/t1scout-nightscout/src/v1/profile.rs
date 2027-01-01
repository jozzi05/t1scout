//! v1 profile endpoints behind one facade: POST, PUT and DELETE (prune) `/api/v1/profile`, DELETE
//! `/api/v1/profile/{id}`, GET `/api/v1/profile` and GET `/api/v1/profile/current` (#153). The binary checks the
//! caller and hands over the audit context, the body or the raw query; storage and translation stay private to this
//! crate (ADR 0006 §1).
//!
//! POST and PUT never read the query string, so `count` and `sort` are ignored (v1-query-033). GET `/profile` reads
//! only `count`; `/profile/current` ignores the query string, as Nightscout does. The DELETEs validate `count`
//! (v1-query-032) and never limit with it; prune reads `keep`. The server has no site display units yet, so a posted
//! profile without `units` answers 400 (KD-91).

use std::borrow::Cow;
use std::ops::RangeInclusive;
use std::sync::Arc;

use axum::body::Bytes;
use axum::http::StatusCode;
use serde::Serializer;
use serde_json::{Number, Value, json};
use sqlx::SqlitePool;
use t1scout_core::audit::AuditContext;
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::id::IdSource;
use t1scout_core::profile::ProfileError;
use t1scout_core::query::{Dir, Filter, InvalidQuery, MAX_LIMIT, QueryError, Visibility};
use t1scout_core::time::{DocInstant, EpochMillis};
use tokio::time::Instant;

use super::entries::list::{READ_DEADLINE, budget};
use super::{V1Error, V1Payload, log_pipeline_refusal, query_refused};
use crate::ids::{NsIdSource, parse_object_id};
use crate::pipeline::PipelineError;
use crate::pipeline::parse::parse_body;
use crate::pipeline::sanitise::MarkupBudget;
use crate::profile::document::to_document;
use crate::profile::translate::{ProfileTranslateError, translate_posted, translate_posted_batch};
use crate::profile::{NsProfile, NsProfileError, NsProfileStore, NsProfileWrite};
use crate::querystring;
use crate::v1_query::{
    COUNT_CLAMP, Count, Method, ParseError, V1Params, parse_whole, resolve_count,
};

/// Fixed v1-profile-021 description (KD-57: Nightscout's `Got: <value>` is omitted).
const INVALID_ID_DESCRIPTION: &str = "Must be 24-character hex string or omit for auto-generation.";
/// v1-profile-001.
const DEFAULT_COUNT: u32 = 10;
/// Fixed v1-profile-030 PUT and v1-profile-040 DELETE description (KD-57: `Got: <value>` omitted).
const HEX_ID_DESCRIPTION: &str = "Must be 24-character hex string.";
/// v1-profile-041: `keep` when absent, and the accepted range.
const DEFAULT_KEEP: u32 = 100;
const KEEP_RANGE: RangeInclusive<u64> = 10..=10_000;
/// Fixed PUT description for an array body (a scalar is already malformed JSON in `parse_body`). PUT takes one
/// object only, so the shared POST text ("Expected an object or array of objects") would ask for a shape PUT refuses.
const PUT_NOT_OBJECT_DESCRIPTION: &str = "Expected an object";

/// The v1 profile endpoints. Cheap to clone; built once at start-up with the store's change feed.
#[derive(Debug, Clone)]
pub struct V1Profile {
    store: NsProfileStore,
    clock: Clock,
}

impl V1Profile {
    /// Production facade: system clock and ids, the store's change feed and the process's drift warner.
    pub fn new(pool: SqlitePool, feed: ChangeFeed, drift: Arc<DriftWarner>) -> Self {
        Self {
            store: NsProfileStore::new(
                pool,
                Clock::System,
                drift,
                IdSource::System,
                NsIdSource::System,
                feed,
            ),
            clock: Clock::System,
        }
    }

    /// Tests: the store's fixed clock and sequence ids, and the same clock for `now`.
    #[cfg(test)]
    pub(crate) fn with_store(store: NsProfileStore, clock: Clock) -> Self {
        Self { store, clock }
    }

    /// `POST /api/v1/profile` (v1-profile-020…024): the stored documents in request order, as a later read returns
    /// them. One object or an array; the first refused document fails the batch (KD-51).
    pub async fn post(&self, ctx: AuditContext, body: Bytes) -> Result<V1Payload, V1Error> {
        let now = DocInstant::new(self.clock.now().get()).map_err(|_| storage_failure("Clock"))?;
        // Parsing and translating a body of up to 16 MiB is CPU work: off the async workers.
        let writes = tokio::task::spawn_blocking(move || prepare(&body, now))
            .await
            .map_err(|_| storage_failure("Join"))??;
        let stored = self.store.write_v1(ctx, writes).await?;
        Ok(V1Payload::json(Value::Array(
            stored.iter().map(v1_document).collect(),
        )))
    }

    /// `GET /api/v1/profile` (v1-profile-001, 002): visible profiles, newest `startDate` first and ties by `_id` as
    /// `/profile/current`, `count` of them (10 by default, at most 1 000: KD-90). `find` and `sort` are ignored, as
    /// Nightscout does. A bad `count` answers 400; any read failure answers 200 `null`.
    pub async fn list(&self, raw_query: &str) -> Result<V1Payload, V1Error> {
        let deadline = Instant::now() + READ_DEADLINE;
        let params = V1Params::decode(raw_query).map_err(query_refused)?;
        let count = resolve_count(&params, Method::Read).map_err(query_refused)?;
        let rows = match count.count {
            Count::Default => DEFAULT_COUNT,
            Count::Limit(n) => n,
            Count::Unlimited => COUNT_CLAMP,
        }
        .min(MAX_LIMIT);
        let read = self
            .store
            .list(
                Filter::And(Vec::new()),
                Visibility::Live,
                Dir::Desc,
                rows,
                budget(deadline),
            )
            .await;
        let body = match read {
            // Serialising up to 1 000 documents (~50 ms, 6.5 MB for Loop-sized ones) is CPU work: off the async
            // workers.
            Ok(profiles) => {
                match tokio::task::spawn_blocking(move || write_documents(&profiles)).await {
                    Ok(Ok(body)) => body,
                    Ok(Err(_)) => read_failed("Serialize", None),
                    Err(_) => read_failed("Join", None),
                }
            }
            Err(err) => read_failed(variant(&err), db_code(&err)),
        };
        Ok(V1Payload::json_bytes(body).with_count_deprecation(count.deprecation))
    }

    /// `PUT /api/v1/profile` (v1-profile-030…032): replace the profile with the body's `_id`, or insert it (no
    /// `_id`, or an unknown one). One object only; an array or any other JSON value answers 400 (Nightscout 500).
    /// Answers the stored document as one object.
    pub async fn put(&self, ctx: AuditContext, body: Bytes) -> Result<V1Payload, V1Error> {
        let now = DocInstant::new(self.clock.now().get()).map_err(|_| storage_failure("Clock"))?;
        let write = tokio::task::spawn_blocking(move || prepare_one(&body, now))
            .await
            .map_err(|_| storage_failure("Join"))??;
        let stored = self.store.replace_v1(ctx, write).await?;
        Ok(V1Payload::json(v1_document(&stored)))
    }

    /// `DELETE /api/v1/profile/{id}` (v1-profile-040): hard-deletes the profile with that `_id` (either hex case,
    /// soft-deleted included). A bad `count` (v1-query-032) or a non-hex `id` answers 400; otherwise always `200 {}`,
    /// also when nothing matched or storage failed (logged at `error`).
    pub async fn delete_by_id(
        &self,
        ctx: AuditContext,
        id: &str,
        raw_query: &str,
    ) -> Result<V1Payload, V1Error> {
        let params = V1Params::decode(raw_query).map_err(query_refused)?;
        resolve_count(&params, Method::Delete).map_err(query_refused)?;
        if parse_object_id(id).is_none() {
            tracing::warn!(variant = "InvalidId", "v1 query refused");
            return Err(V1Error::Status {
                status: StatusCode::BAD_REQUEST,
                message: "Invalid _id format",
                description: Some(HEX_ID_DESCRIPTION),
            });
        }
        if let Err(err) = self.store.delete_by_ns_id(ctx, id).await {
            tracing::error!(
                variant = variant(&err),
                code = db_code(&err).as_deref(),
                "v1 profile delete failed"
            );
        }
        Ok(V1Payload::json(json!({})))
    }

    /// `DELETE /api/v1/profile?keep=N` (v1-profile-041): keeps the newest `keep` profiles (100 by default) in
    /// Nightscout order, soft-deleted included, and deletes the rest and every profile without `startDate`; nothing
    /// when there are at most `keep`. A bad `count` or `keep` answers 400; a storage failure 500 `Mongo Error`,
    /// with the chunks already deleted staying deleted.
    pub async fn prune(&self, ctx: AuditContext, raw_query: &str) -> Result<V1Payload, V1Error> {
        let deadline = Instant::now() + READ_DEADLINE;
        let params = V1Params::decode(raw_query).map_err(query_refused)?;
        resolve_count(&params, Method::Delete).map_err(query_refused)?;
        let Some(keep) = keep_count(raw_query) else {
            tracing::warn!(variant = "InvalidKeep", "v1 query refused");
            return Err(V1Error::Status {
                status: StatusCode::BAD_REQUEST,
                message: "Invalid keep count",
                description: Some("Must be a whole number between 10 and 10000."),
            });
        };
        let n = self
            .store
            .prune(ctx, keep, budget(deadline))
            .await
            .map_err(prune_failure)?;
        Ok(V1Payload::json(if n == 0 {
            json!({"deletedCount": 0, "n": 0})
        } else {
            json!({"acknowledged": true, "deletedCount": n, "n": n})
        }))
    }

    /// `GET /api/v1/profile/current` (v1-profile-003): one object, or `null` without a visible profile. Any read
    /// failure answers 500 `Internal Server Error`.
    pub async fn current(&self) -> Result<V1Payload, V1Error> {
        match self.store.current().await {
            Ok(Some(profile)) => Ok(V1Payload::json(v1_document(&profile))),
            Ok(None) => Ok(V1Payload::json(Value::Null)),
            Err(err) => {
                tracing::error!(variant = variant(&err), "v1 profile read failed");
                Err(V1Error::Status {
                    status: StatusCode::INTERNAL_SERVER_ERROR,
                    message: "Internal Server Error",
                    description: None,
                })
            }
        }
    }
}

fn prepare(body: &[u8], now: DocInstant) -> Result<Vec<NsProfileWrite>, V1Error> {
    let value = parse_body(body).map_err(pipeline_refused)?;
    Ok(translate_posted_batch(value, now, None)?)
}

/// A JSON array of [`v1_document`]s, written one document at a time, so at most one document's `Value` is alive.
fn write_documents(profiles: &[NsProfile]) -> Result<Bytes, serde_json::Error> {
    let mut out = serde_json::Serializer::new(Vec::new());
    out.collect_seq(profiles.iter().map(v1_document))?;
    Ok(Bytes::from(out.into_inner()))
}

/// v1-profile-002: a failed list read answers 200 `null`, logged at `error` with the variant name and SQLite code
/// only.
fn read_failed(variant: &'static str, code: Option<Cow<'_, str>>) -> Bytes {
    tracing::error!(variant, code = code.as_deref(), "v1 profile read failed");
    Bytes::from_static(b"null")
}

/// The SQLite error code behind a database failure (BUSY, CORRUPT, IOERR, …), for the operator.
fn db_code(err: &NsProfileError) -> Option<Cow<'_, str>> {
    match err {
        NsProfileError::Db(db)
        | NsProfileError::Core(ProfileError::Db(db))
        | NsProfileError::Query(QueryError::Db(db))
        | NsProfileError::PruneDelete(QueryError::Db(db)) => {
            db.as_database_error().and_then(|e| e.code())
        }
        _ => None,
    }
}

/// The PUT body: one object. A non-object body and a non-hex `_id` answer PUT's own descriptions (v1-profile-030).
fn prepare_one(body: &[u8], now: DocInstant) -> Result<NsProfileWrite, V1Error> {
    let value = parse_body(body).map_err(pipeline_refused)?;
    if !value.is_object() {
        tracing::warn!(variant = "InvalidPayload", "v1 profile body refused");
        return Err(V1Error::Status {
            status: StatusCode::BAD_REQUEST,
            message: "Invalid profile payload",
            description: Some(PUT_NOT_OBJECT_DESCRIPTION),
        });
    }
    match translate_posted(value, now, None, None, &mut MarkupBudget::per_request()) {
        Ok(write) => Ok(write),
        Err(ProfileTranslateError::InvalidId { doc }) => {
            tracing::warn!(variant = "InvalidId", doc, "v1 profile body refused");
            Err(V1Error::Status {
                status: StatusCode::BAD_REQUEST,
                message: "Invalid _id format",
                description: Some(HEX_ID_DESCRIPTION),
            })
        }
        Err(err) => Err(err.into()),
    }
}

/// `keep` (v1-profile-041): absent → 100; else one plain `keep` of JS-trimmed decimal digits in 10…10 000. A
/// repeated or bracketed `keep`, or any other text (`1e2`, `0x10`, `20.0`), is `None`.
fn keep_count(raw_query: &str) -> Option<u32> {
    let pairs = querystring::decode(raw_query).ok()?;
    let mut keeps = pairs
        .iter()
        .filter(|(key, _)| key == "keep" || key.starts_with("keep["));
    let Some((key, value)) = keeps.next() else {
        return Some(DEFAULT_KEEP);
    };
    if key != "keep" || keeps.next().is_some() {
        return None;
    }
    parse_whole(value)
        .filter(|n| KEEP_RANGE.contains(n))
        .and_then(|n| u32::try_from(n).ok())
}

/// The stored document plus the server stamps Nightscout adds on write (v1-profile-024), as epoch milliseconds.
fn v1_document(profile: &NsProfile) -> Value {
    let mut doc = to_document(profile);
    if let Value::Object(map) = &mut doc {
        for (key, stamp) in [
            ("srvModified", profile.core.modified_at),
            ("srvCreated", profile.core.server_created_at),
        ] {
            if let Some(ms) = stamp.map(EpochMillis::get) {
                map.insert(key.to_owned(), Value::Number(Number::from(ms)));
            }
        }
    }
    doc
}

/// A failed prune chunk was already logged at `error` by [`t1scout_core::query::delete_by_filter`] (collection,
/// variant, `deleted_so_far`), so the facade adds only a `debug` line for it. A filter the engine refuses up front
/// is not logged there and maps like any query refusal; a failed boundary read maps (and logs) as usual.
fn prune_failure(err: NsProfileError) -> V1Error {
    match err {
        NsProfileError::PruneDelete(QueryError::Invalid(invalid)) => {
            NsProfileError::Query(QueryError::Invalid(invalid)).into()
        }
        NsProfileError::PruneDelete(_) => {
            tracing::debug!("v1 profile prune failed (logged by delete-by-filter)");
            V1Error::Mongo
        }
        other => other.into(),
    }
}

/// Logs a 500 once, with the error variant only (never values, ids or health data), and answers `Mongo Error`.
fn storage_failure(variant: &'static str) -> V1Error {
    tracing::error!(variant, "v1 profile request failed");
    V1Error::Mongo
}

fn variant(err: &NsProfileError) -> &'static str {
    match err {
        NsProfileError::DuplicateId => "DuplicateId",
        NsProfileError::TooMany => "TooMany",
        NsProfileError::Core(ProfileError::TooMany) => "Core(TooMany)",
        NsProfileError::Core(ProfileError::TooManyStores) => "Core(TooManyStores)",
        NsProfileError::Core(ProfileError::TooManyScheduleItems) => "Core(TooManyScheduleItems)",
        NsProfileError::Core(ProfileError::DuplicateStoreName) => "Core(DuplicateStoreName)",
        NsProfileError::Core(ProfileError::StoreUnitMismatch) => "Core(StoreUnitMismatch)",
        NsProfileError::Core(ProfileError::DuplicateId) => "Core(DuplicateId)",
        NsProfileError::Core(ProfileError::Missing) => "Core(Missing)",
        NsProfileError::Core(ProfileError::ClockExhausted) => "Core(ClockExhausted)",
        NsProfileError::Core(ProfileError::Db(_)) => "Core(Db)",
        NsProfileError::Db(_) => "Db",
        NsProfileError::Query(QueryError::Invalid(_)) => "Query(Invalid)",
        NsProfileError::Query(QueryError::Timeout) => "Query(Timeout)",
        NsProfileError::Query(QueryError::Db(_)) => "Query(Db)",
        NsProfileError::Query(QueryError::Cursor) => "Query(Cursor)",
        NsProfileError::PruneDelete(QueryError::Invalid(_)) => "PruneDelete(Invalid)",
        NsProfileError::PruneDelete(QueryError::Timeout) => "PruneDelete(Timeout)",
        NsProfileError::PruneDelete(QueryError::Db(_)) => "PruneDelete(Db)",
        NsProfileError::PruneDelete(QueryError::Cursor) => "PruneDelete(Cursor)",
        NsProfileError::MissingNsRow => "MissingNsRow",
        NsProfileError::OrphanCompanion => "OrphanCompanion",
        NsProfileError::CompanionWrite => "CompanionWrite",
    }
}

/// A query the engine refuses (bind, depth or list caps) is a 400, logged at `warn`. Every other store failure is a
/// 500 `Mongo Error` (v1-profile-023: a stored `_id` is Mongo's duplicate key error), logged at `error` with the
/// variant name and, for database errors, the SQLite result code; never values.
impl From<NsProfileError> for V1Error {
    fn from(err: NsProfileError) -> Self {
        let code = db_code(&err);
        match err {
            // A limit or chunk outside the engine's range can only come from our own clamp: a bug, not a client error.
            NsProfileError::Query(QueryError::Invalid(
                InvalidQuery::Limit | InvalidQuery::DeleteRows,
            )) => {}
            NsProfileError::Query(QueryError::Invalid(invalid)) => {
                tracing::warn!(variant = "Query(Invalid)", "v1 query refused");
                return Self::Query(ParseError::Invalid(invalid));
            }
            NsProfileError::DuplicateId => {
                // A client re-posting a stored `_id` is a client mistake, not a server fault.
                tracing::warn!(variant = variant(&err), "v1 profile request failed");
                return Self::Mongo;
            }
            _ => {}
        }
        tracing::error!(
            variant = variant(&err),
            code = code.as_deref(),
            "v1 profile request failed"
        );
        Self::Mongo
    }
}

/// Translation 400s, logged at `warn` with the variant and document index or field path, never values (an uploader
/// stuck retrying a 400 must be visible to the operator).
impl From<ProfileTranslateError> for V1Error {
    fn from(err: ProfileTranslateError) -> Self {
        match err {
            ProfileTranslateError::Pipeline(err) => pipeline_refused(err),
            ProfileTranslateError::InvalidId { doc } => {
                tracing::warn!(variant = "InvalidId", doc, "v1 body refused");
                Self::Status {
                    status: StatusCode::BAD_REQUEST,
                    message: "Invalid _id format",
                    description: Some(INVALID_ID_DESCRIPTION),
                }
            }
        }
    }
}

fn pipeline_refused(err: PipelineError) -> V1Error {
    log_pipeline_refusal(&err);
    V1Error::Pipeline(err)
}

#[cfg(test)]
#[path = "profile_tests.rs"]
mod tests;
