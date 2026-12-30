//! v1 entries endpoints behind one facade: POST `/api/v1/entries` and DELETE `/api/v1/entries?find…`. The binary checks the
//! caller and hands over the audit context, the body or the raw query; storage, the renderer and the query
//! collection stay private to this crate (ADR 0006 §1).
//!
//! `count` (v1-query-033) and `sort` are ignored on POST, which never reads the query string. DELETE validates `count`
//! (v1-query-032: `count=0` → 400) but never limits the delete with it, and ignores `sort` (upstream `remove` has
//! none). DELETE `/api/v1/entries/{spec}` (by id, by type, `*`) is a separate change (#143).

use std::sync::Arc;

use axum::body::Bytes;
use serde_json::{Value, json};
use sqlx::SqlitePool;
use t1scout_core::audit::AuditContext;
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::id::IdSource;
use t1scout_core::query::{InvalidQuery, QueryError};

use super::{V1Error, V1Payload};
use crate::entries::render::from_written;
use crate::entries::{ENTRIES, EntriesStore, NsEntriesError, PrepareV1Error, prepare_v1_entries};
use crate::ids::NsIdSource;
use crate::pipeline::PipelineError;
use crate::pipeline::error::{FieldPath, Reason};
use crate::v1_query::{Method, ParseError, V1Params, build_find, resolve_count};

/// The v1 entries endpoints. Cheap to clone; built once at start-up with the store's change feed.
#[derive(Debug, Clone)]
pub struct V1Entries {
    store: EntriesStore,
    clock: Clock,
}

impl V1Entries {
    /// Production facade: system clock and ids, the store's change feed and the process's drift warner.
    pub fn new(pool: SqlitePool, feed: ChangeFeed, drift: Arc<DriftWarner>) -> Self {
        Self {
            store: EntriesStore::new(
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
    pub(crate) fn with_store(store: EntriesStore, clock: Clock) -> Self {
        Self { store, clock }
    }

    /// `POST /api/v1/entries` (v1-entries-050…057): the stored documents in request order, always JSON.
    pub async fn post(&self, ctx: AuditContext, body: Bytes) -> Result<V1Payload, V1Error> {
        let docs = prepare_v1_entries(body, self.clock.now()).await?;
        let written = self.store.write_v1(ctx, docs).await?;
        Ok(V1Payload::json(Value::Array(
            written.iter().map(from_written).collect(),
        )))
    }

    /// `DELETE /api/v1/entries?find…` (v1-entries-072, 073): everything `find` matches, `type` not forced, soft-deleted
    /// rows included; `{"acknowledged":true,"deletedCount":N,"n":N}`. `raw_query` is the query string without `?`.
    pub async fn delete(&self, ctx: AuditContext, raw_query: &str) -> Result<V1Payload, V1Error> {
        let params = V1Params::decode(raw_query)?;
        // Validation only: a bad `count` wins over `find` and answers 400, a valid one does not limit the delete.
        resolve_count(&params, Method::Delete)?;
        let find = params.find()?.clone();
        let now = self.clock.now();
        // `build_find` compiles user regexes (budget charged in the parser), so it runs off the async workers.
        let (filter, _visibility) =
            tokio::task::spawn_blocking(move || build_find(&find, &ENTRIES, Method::Delete, now))
                .await
                .map_err(|_| storage_failure("Join"))??;
        let n = self.store.delete_by_filter(ctx, &filter).await?;
        Ok(V1Payload::json(
            json!({"acknowledged": true, "deletedCount": n, "n": n}),
        ))
    }
}

/// Logs a 500 once, with the error variant only (never values, ids or health data), and answers `Mongo Error`.
fn storage_failure(variant: &'static str) -> V1Error {
    tracing::error!(variant, "v1 entries request failed");
    V1Error::Mongo
}

/// Logging per `NsEntriesError`'s contract: `Extra` and `MissingDate` at `warn` with the variant and document index,
/// query `Invalid` at `warn` with the variant, everything else at `error` with the variant name only.
impl From<NsEntriesError> for V1Error {
    fn from(err: NsEntriesError) -> Self {
        match err {
            NsEntriesError::Extra { doc, err } => {
                tracing::warn!(variant = "Extra", doc, "v1 entries write refused");
                Self::Pipeline(PipelineError::Extra {
                    doc: Some(doc),
                    err,
                })
            }
            NsEntriesError::MissingDate { doc } => {
                tracing::warn!(variant = "MissingDate", doc, "v1 entries write refused");
                Self::Pipeline(PipelineError::Field {
                    path: FieldPath::At(format!("[{doc}]")),
                    reason: Reason::Missing {
                        field: "date".to_owned(),
                    },
                })
            }
            // A limit or chunk outside the engine's range can only come from our own clamp: a bug, not a client error.
            NsEntriesError::Query(QueryError::Invalid(
                InvalidQuery::Limit | InvalidQuery::DeleteRows,
            )) => storage_failure("Query(Invalid)"),
            NsEntriesError::Query(QueryError::Invalid(invalid)) => {
                tracing::warn!(variant = "Query(Invalid)", "v1 entries query refused");
                Self::Query(ParseError::Invalid(invalid))
            }
            NsEntriesError::Query(QueryError::Timeout) => storage_failure("Query(Timeout)"),
            NsEntriesError::Query(QueryError::Db(_)) => storage_failure("Query(Db)"),
            NsEntriesError::Query(QueryError::Cursor) => storage_failure("Query(Cursor)"),
            NsEntriesError::ExtraText => storage_failure("ExtraText"),
            NsEntriesError::DuplicateId => storage_failure("DuplicateId"),
            NsEntriesError::Core(_) => storage_failure("Core"),
            NsEntriesError::Db(_) => storage_failure("Db"),
            NsEntriesError::Plan(_) => storage_failure("Plan"),
        }
    }
}

impl From<PrepareV1Error> for V1Error {
    fn from(err: PrepareV1Error) -> Self {
        match err {
            PrepareV1Error::Pipeline(err) => Self::Pipeline(err),
            PrepareV1Error::Join(_) => storage_failure("Join"),
            PrepareV1Error::Clock => storage_failure("Clock"),
        }
    }
}

#[cfg(test)]
#[path = "entries_tests.rs"]
mod tests;
