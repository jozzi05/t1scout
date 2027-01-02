//! v1 profile endpoints behind one facade: POST, PUT and DELETE (prune) `/api/v1/profile`, DELETE
//! `/api/v1/profile/{id}`, GET `/api/v1/profile`, GET `/api/v1/profile/current` and GET `/api/v1/profiles` (#153).
//! The binary checks the caller and hands over the audit context, the body or the raw query; storage and translation
//! stay private to this crate (ADR 0006 §1).
//!
//! POST and PUT never read the query string, so `count` and `sort` are ignored (v1-query-033). GET `/profile` reads
//! only `count`; `/profile/current` ignores the query string, as Nightscout does; `/profiles` reads `count`,
//! `sort[startDate]` and `find`. The DELETEs validate `count` (v1-query-032) and never limit with it; prune reads
//! `keep`. The server has no site display units yet, so a posted profile without `units` answers 400 (KD-91).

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

use super::failure::{engine_refusal, log_storage_failure, storage_failure};
use super::stream::{READ_DEADLINE, budget};
use super::{V1Error, V1Payload, pipeline_refused, query_refused};
use crate::ids::{NsIdSource, parse_object_id};
use crate::pipeline::parse::parse_body;
use crate::pipeline::sanitise::MarkupBudget;
use crate::profile::document::to_document;
use crate::profile::translate::{ProfileTranslateError, translate_posted, translate_posted_batch};
use crate::profile::{
    NsProfile, NsProfileError, NsProfileStore, NsProfileWrite, PROFILES, ProfileField,
};
use crate::querystring;
use crate::v1_query::{
    COUNT_CLAMP, Count, CountOutcome, Method, ParseError, V1Params, build_find, parse_whole,
    resolve_count, resolve_profile_sort,
};

/// Storage-failure log message for this facade.
const FAILED: &str = "v1 profile request failed";
/// Read-failure log message for GET `/profile` and `/profile/current`.
const READ_FAILED: &str = "v1 profile read failed";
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
        let now = DocInstant::new(self.clock.now().get())
            .map_err(|_| storage_failure!(FAILED, "Clock"))?;
        // Parsing and translating a body of up to 16 MiB is CPU work: off the async workers.
        let writes = tokio::task::spawn_blocking(move || prepare(&body, now))
            .await
            .map_err(|_| storage_failure!(FAILED, "Join"))??;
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
        let read = self
            .store
            .list(
                Filter::And(Vec::new()),
                Visibility::Live,
                Dir::Desc,
                rows(count.count),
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
        let now = DocInstant::new(self.clock.now().get())
            .map_err(|_| storage_failure!(FAILED, "Clock"))?;
        let write = tokio::task::spawn_blocking(move || prepare_one(&body, now))
            .await
            .map_err(|_| storage_failure!(FAILED, "Join"))??;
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
            log_storage_failure!("v1 profile delete failed", variant(&err), db_code(&err));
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

    /// `GET /api/v1/profiles` (v1-profile-004…008): `list`'s order and cap over the profiles `find` selects, with the
    /// 4-day `startDate` window unless `startDate` or `_id` is constrained. `sort[startDate]=1` reverses the order,
    /// ties included. A refused query answers 400; any read failure answers 500 `Unable to read profiles`.
    pub async fn list_query(&self, raw_query: &str) -> Result<V1Payload, V1Error> {
        let deadline = Instant::now() + READ_DEADLINE;
        let (raw, now) = (raw_query.to_owned(), self.clock.now());
        // `build_find` compiles user regexes: off the async workers.
        let plan = tokio::task::spawn_blocking(move || plan_profiles(&raw, now))
            .await
            .map_err(|_| profiles_failed("Join", None))?
            .map_err(query_refused)?;
        let profiles = self
            .store
            .list(
                plan.filter,
                plan.visibility,
                plan.dir,
                rows(plan.count.count),
                budget(deadline),
            )
            .await
            .map_err(profiles_read_error)?;
        let body = tokio::task::spawn_blocking(move || write_documents(&profiles))
            .await
            .map_err(|_| profiles_failed("Join", None))?
            .map_err(|_| profiles_failed("Serialize", None))?;
        Ok(V1Payload::json_bytes(body).with_count_deprecation(plan.count.deprecation))
    }

    /// `GET /api/v1/profile/current` (v1-profile-003): one object, or `null` without a visible profile. Any read
    /// failure answers 500 `Internal Server Error`.
    pub async fn current(&self) -> Result<V1Payload, V1Error> {
        match self.store.current().await {
            Ok(Some(profile)) => Ok(V1Payload::json(v1_document(&profile))),
            Ok(None) => Ok(V1Payload::json(Value::Null)),
            Err(err) => {
                log_storage_failure!(READ_FAILED, variant(&err), None);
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

/// What a `/profiles` query string selects.
struct ProfilesPlan {
    filter: Filter<ProfileField>,
    visibility: Visibility,
    dir: Dir,
    count: CountOutcome,
}

/// `count` first (a bad count wins, v1-query-031), then `sort`, then `find`. `build_find` compiles user regexes:
/// call this off the async workers.
fn plan_profiles(raw_query: &str, now: EpochMillis) -> Result<ProfilesPlan, ParseError> {
    let params = V1Params::decode(raw_query)?;
    let count = resolve_count(&params, Method::Read)?;
    let dir = resolve_profile_sort(&params)?;
    let (filter, visibility) = build_find(params.find()?, &PROFILES, Method::Read, now)?;
    Ok(ProfilesPlan {
        filter,
        visibility,
        dir,
        count,
    })
}

/// Rows of a v1 profile read: 10 by default, at most [`MAX_LIMIT`] (KD-90).
fn rows(count: Count) -> u32 {
    match count {
        Count::Default => DEFAULT_COUNT,
        Count::Limit(n) => n,
        Count::Unlimited => COUNT_CLAMP,
    }
    .min(MAX_LIMIT)
}

/// A query the engine refuses (bind, depth or list caps) is a 400 through `From`; our own clamp and every other
/// store failure are [`profiles_failed`].
fn profiles_read_error(err: NsProfileError) -> V1Error {
    match err {
        NsProfileError::Query(QueryError::Invalid(
            InvalidQuery::Limit | InvalidQuery::DeleteRows,
        )) => profiles_failed(variant(&err), None),
        NsProfileError::Query(QueryError::Invalid(_)) => V1Error::from(err),
        _ => profiles_failed(variant(&err), db_code(&err)),
    }
}

/// v1-profile-006: a failed `/profiles` read answers 500 `Unable to read profiles`, logged at `error` with the
/// variant name and SQLite code only.
fn profiles_failed(variant: &'static str, code: Option<Cow<'_, str>>) -> V1Error {
    tracing::error!(variant, code = code.as_deref(), "v1 profile read failed");
    V1Error::Status {
        status: StatusCode::INTERNAL_SERVER_ERROR,
        message: "Unable to read profiles",
        description: None,
    }
}

/// v1-profile-002: a failed list read answers 200 `null`, logged at `error` with the variant name and SQLite code
/// only.
fn read_failed(variant: &'static str, code: Option<Cow<'_, str>>) -> Bytes {
    log_storage_failure!(READ_FAILED, variant, code);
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
        match err {
            NsProfileError::Query(QueryError::Invalid(invalid)) => {
                engine_refusal!(invalid, storage_failure!(FAILED, "Query(Invalid)"))
            }
            NsProfileError::DuplicateId => {
                // A client re-posting a stored `_id` is a client mistake, not a server fault.
                tracing::warn!(variant = variant(&err), "v1 profile request failed");
                Self::Mongo
            }
            _ => storage_failure!(FAILED, variant(&err), db_code(&err)),
        }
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

#[cfg(test)]
#[path = "profile_tests.rs"]
mod tests;
