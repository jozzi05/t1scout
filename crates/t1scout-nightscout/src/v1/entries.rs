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
use t1scout_core::entries::EntriesError;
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
        let params = V1Params::decode(raw_query).map_err(query_refused)?;
        // Validation only: a bad `count` wins over `find` and answers 400, a valid one does not limit the delete.
        resolve_count(&params, Method::Delete).map_err(query_refused)?;
        let find = params.find().map_err(query_refused)?.clone();
        let now = self.clock.now();
        // `build_find` compiles user regexes (budget charged in the parser), so it runs off the async workers.
        let (filter, _visibility) =
            tokio::task::spawn_blocking(move || build_find(&find, &ENTRIES, Method::Delete, now))
                .await
                .map_err(|_| storage_failure("Join"))?
                .map_err(query_refused)?;
        let n = self
            .store
            .delete_by_filter(ctx, &filter)
            .await
            .map_err(delete_failure)?;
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

/// [`storage_failure`] plus the SQLite result code (`SQLITE_FULL` "13", `SQLITE_BUSY` "5", …), so an operator can
/// tell a full disk from a busy or corrupt database. The code is never a value; errors without one log none.
fn db_failure(variant: &'static str, err: &sqlx::Error) -> V1Error {
    let code = err.as_database_error().and_then(|e| e.code());
    tracing::error!(variant, code = code.as_deref(), "v1 entries request failed");
    V1Error::Mongo
}

/// A refused query string (GET or DELETE): `warn` with the reason. `ParseError`'s text is static by contract (no values,
/// regex source, `token` or `secret`); the query carries no field path beyond what that text names.
fn query_refused(err: ParseError) -> V1Error {
    tracing::warn!(variant = "Query", reason = %err, "v1 entries query refused");
    V1Error::Query(err)
}

/// Delete storage failures were already logged at `error` by [`t1scout_core::query::delete_by_filter`] (collection,
/// variant, `deleted_so_far`), so the facade adds only a `debug` line for them; every other error maps as usual.
fn delete_failure(err: NsEntriesError) -> V1Error {
    match err {
        NsEntriesError::Query(QueryError::Timeout | QueryError::Db(_) | QueryError::Cursor) => {
            tracing::debug!("v1 entries delete failed (logged by delete-by-filter)");
            V1Error::Mongo
        }
        other => other.into(),
    }
}

/// Logging per `NsEntriesError`'s contract: `Extra` and `MissingDate` at `warn` with the variant and document index,
/// query `Invalid` at `warn` with the variant, everything else at `error` with the variant name, plus the SQLite
/// result code for database errors.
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
            NsEntriesError::Query(QueryError::Db(err)) => db_failure("Query(Db)", &err),
            NsEntriesError::Query(QueryError::Cursor) => storage_failure("Query(Cursor)"),
            NsEntriesError::ExtraText => storage_failure("ExtraText"),
            NsEntriesError::DuplicateId => storage_failure("DuplicateId"),
            NsEntriesError::Core(EntriesError::TooMany) => storage_failure("Core(TooMany)"),
            NsEntriesError::Core(EntriesError::Missing) => storage_failure("Core(Missing)"),
            NsEntriesError::Core(EntriesError::ClockExhausted) => {
                storage_failure("Core(ClockExhausted)")
            }
            NsEntriesError::Core(EntriesError::Db(err)) => db_failure("Core(Db)", &err),
            NsEntriesError::Db(err) => db_failure("Db", &err),
            NsEntriesError::Plan(_) => storage_failure("Plan"),
        }
    }
}

/// Pipeline 400s are logged at `warn` with the variant, the document index and the field path: never values. An
/// uploader stuck retrying a 400 must be visible to the operator. Entries paths name modelled fields only (unknown
/// keys go to `extra`), and every path is capped at `MAX_ERROR_TEXT`.
impl From<PrepareV1Error> for V1Error {
    fn from(err: PrepareV1Error) -> Self {
        match err {
            PrepareV1Error::Pipeline(err) => {
                log_pipeline_refusal(&err);
                Self::Pipeline(err)
            }
            PrepareV1Error::Join(_) => storage_failure("Join"),
            PrepareV1Error::Clock => storage_failure("Clock"),
        }
    }
}

fn log_pipeline_refusal(err: &PipelineError) {
    const MESSAGE: &str = "v1 entries body refused";
    match err {
        PipelineError::Syntax { line, column } => {
            tracing::warn!(variant = "Syntax", line, column, "{MESSAGE}");
        }
        PipelineError::BodyTooComplex => tracing::warn!(variant = "BodyTooComplex", "{MESSAGE}"),
        PipelineError::Cap { doc, .. } => tracing::warn!(variant = "Cap", doc, "{MESSAGE}"),
        PipelineError::Extra { doc, .. } => tracing::warn!(variant = "Extra", doc, "{MESSAGE}"),
        PipelineError::Field { path, .. } => {
            tracing::warn!(variant = "Field", path = %path, "{MESSAGE}");
        }
        PipelineError::TooManyDocuments { .. } => {
            tracing::warn!(variant = "TooManyDocuments", "{MESSAGE}");
        }
        PipelineError::InvalidPayload { .. } => {
            tracing::warn!(variant = "InvalidPayload", "{MESSAGE}");
        }
    }
}

#[path = "entries_list.rs"]
pub(crate) mod list;

pub use list::ListSpec;

#[cfg(test)]
#[path = "entries_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "entries_list_tests.rs"]
mod list_tests;
