//! The run report (mig-rep-001, mig-rep-010…013) and the skip details of `ns_import_skips`.
//!
//! Privacy (mig-rep-030): a skip row holds the collection, the document's `_id` or source position, a reason token,
//! a fixed field name and a fixed detail token, never a value. The report never holds the source key, a
//! checkpoint, or the run's quiet and stamp modes.

use serde::Serialize;
use sqlx::{QueryBuilder, Sqlite, SqliteConnection};
use t1scout_core::audit::Actor;
use t1scout_core::db::{WRITE_BINDS_PER_STATEMENT, build_batch_query};
use t1scout_core::import::ImportSource;
use t1scout_core::text::BoundedText;

use super::{FailureCause, Fidelity, ImportCollection, ImportError, RunId, RunState};

/// Most skip rows one [`ImportEngine::skips`](super::ImportEngine::skips) page returns.
pub(crate) const MAX_SKIP_PAGE: u16 = 1_000;
const MAX_FIELD_CHARS: usize = 128;
const MAX_DETAIL_CHARS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type, Serialize)]
#[sqlx(rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub(crate) enum SkipKind {
    /// The document was not imported.
    Skip,
    /// Not imported: the stored document was not written by migration or changed in t1scout (mig-id-015).
    Conflict,
    /// Imported; one field was dropped or substituted (mig-rep-013).
    Field,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type, Serialize)]
#[sqlx(rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub(crate) enum SkipReason {
    DuplicateId,
    UnsupportedId,
    MissingId,
    UnsupportedValue,
    TooLargeOrDeep,
    NotJson,
    NotObject,
    NotWrittenByMigration,
    ChangedInT1scout,
    UncastableField,
    MissingField,
    OverCap,
    NotNumeric,
    OutOfRange,
}

/// One skip detail to store. `field` and `detail` are fixed tokens from the engine or a converter.
#[derive(Debug, Clone)]
pub(crate) struct NewSkip {
    pub(crate) collection: ImportCollection,
    pub(crate) kind: SkipKind,
    pub(crate) reason: SkipReason,
    pub(crate) ns_id: Option<BoundedText<1024>>,
    pub(crate) position: u64,
    pub(crate) field: Option<&'static str>,
    pub(crate) detail: Option<&'static str>,
}

impl NewSkip {
    /// The column CHECKs, in Rust: a non-empty `_id`, a position SQLite can store, bounded tokens.
    fn is_valid(&self) -> bool {
        let short = |text: Option<&str>, max: usize| text.is_none_or(|t| t.chars().count() <= max);
        self.ns_id.as_ref().is_none_or(|id| !id.as_str().is_empty())
            && i64::try_from(self.position).is_ok()
            && short(self.field, MAX_FIELD_CHARS)
            && short(self.detail, MAX_DETAIL_CHARS)
    }
}

const SKIP_BINDS_PER_ROW: usize = 9;
pub(super) const SKIP_ROWS_PER_CHUNK: usize = WRITE_BINDS_PER_STATEMENT / SKIP_BINDS_PER_ROW;

pub(super) const MAX_SEQ_SQL: &str =
    "SELECT coalesce(max(seq), 0) FROM ns_import_skips WHERE run_id = ?1";

/// The batched skip INSERT; production and the EXPLAIN test share it. `first_seq` numbers the chunk's rows.
pub(super) fn insert_skips_query(
    run: RunId,
    first_seq: i64,
    chunk: &[NewSkip],
) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(
        "INSERT INTO ns_import_skips (run_id, seq, collection, kind, reason, ns_id, position, field, detail) ",
    );
    let mut seq = first_seq;
    query.push_values(chunk, |mut row, skip| {
        row.push_bind(run.get())
            .push_bind(seq)
            .push_bind(skip.collection)
            .push_bind(skip.kind)
            .push_bind(skip.reason)
            .push_bind(skip.ns_id.as_ref().map(|id| id.as_str().to_owned()))
            .push_bind(i64::try_from(skip.position).unwrap_or(i64::MAX))
            .push_bind(skip.field)
            .push_bind(skip.detail);
        seq += 1;
    });
    query
}

/// Appends skip rows to the run, numbered after the run's last one. Rows that break a column CHECK are refused
/// before any SQL (`Internal`: a bug in the engine or a converter). Never commits.
pub(crate) async fn insert_skips(
    conn: &mut SqliteConnection,
    run: RunId,
    skips: &[NewSkip],
) -> Result<(), ImportError> {
    if skips.is_empty() {
        return Ok(());
    }
    if !skips.iter().all(NewSkip::is_valid) {
        return Err(ImportError::Internal);
    }
    let mut next: i64 = sqlx::query_scalar(MAX_SEQ_SQL)
        .bind(run.get())
        .fetch_one(&mut *conn)
        .await?;
    for chunk in skips.chunks(SKIP_ROWS_PER_CHUNK) {
        let first = next + 1;
        let mut query = insert_skips_query(run, first, chunk);
        build_batch_query(&mut query, chunk.len(), SKIP_ROWS_PER_CHUNK)
            .execute(&mut *conn)
            .await?;
        next += i64::try_from(chunk.len()).map_err(|_| ImportError::Internal)?;
    }
    Ok(())
}

/// The report of one run: the JSON of mig-rep-001. Keys: `run`, `source`, `fidelity`, `sourceVersion`,
/// `versionNotTested`, `actor` (`kind`, `id`), `startedAt`, `endedAt`, `result`, `failure`, `collections`.
/// Times are epoch milliseconds.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RunReport {
    pub(crate) run: RunId,
    pub(crate) source: &'static str,
    pub(crate) fidelity: Fidelity,
    pub(crate) source_version: Option<String>,
    pub(crate) version_not_tested: bool,
    pub(crate) actor: ReportActor,
    pub(crate) started_at: i64,
    pub(crate) ended_at: Option<i64>,
    pub(crate) result: RunState,
    pub(crate) failure: Option<FailureCause>,
    pub(crate) collections: Vec<CollectionReport>,
}

/// Who ran it: the actor kind and, for a token, its id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ReportActor {
    pub(crate) kind: &'static str,
    pub(crate) id: Option<String>,
}

impl From<Actor> for ReportActor {
    fn from(actor: Actor) -> Self {
        Self {
            kind: actor.as_str(),
            id: actor.actor_id().map(|id| id.as_uuid().to_string()),
        }
    }
}

/// Counters of one collection (mig-rep-011) and its skip counts by kind and reason. Keys: `collection`, `done`,
/// `read`, `inserted`, `updated`, `unchanged`, `skipped`, `conflicts`, `softDeleted`, `written`, `skips`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CollectionReport {
    pub(crate) collection: ImportCollection,
    pub(crate) done: bool,
    pub(crate) read: i64,
    pub(crate) inserted: i64,
    pub(crate) updated: i64,
    pub(crate) unchanged: i64,
    pub(crate) skipped: i64,
    pub(crate) conflicts: i64,
    pub(crate) soft_deleted: i64,
    pub(crate) written: i64,
    #[sqlx(skip)]
    pub(crate) skips: Vec<SkipCount>,
}

/// Keys: `kind`, `reason`, `count`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) struct SkipCount {
    pub(crate) kind: SkipKind,
    pub(crate) reason: SkipReason,
    pub(crate) count: i64,
}

/// One stored skip detail, as `skips` pages them. Keys: `seq`, `collection`, `kind`, `reason`, `nsId`,
/// `position`, `field`, `detail`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SkipRow {
    pub(crate) seq: i64,
    pub(crate) collection: ImportCollection,
    pub(crate) kind: SkipKind,
    pub(crate) reason: SkipReason,
    pub(crate) ns_id: Option<String>,
    pub(crate) position: i64,
    pub(crate) field: Option<String>,
    pub(crate) detail: Option<String>,
}

#[derive(sqlx::FromRow)]
struct RunRow {
    id: i64,
    state: RunState,
    failure: Option<FailureCause>,
    source_kind: String,
    fidelity: Fidelity,
    source_version: Option<String>,
    version_tested: bool,
    actor_kind: String,
    actor_id: Option<Vec<u8>>,
    started_at: i64,
    ended_at: Option<i64>,
}

pub(super) const RUN_SQL: &str = "SELECT id, state, failure, source_kind, fidelity, source_version, \
     version_tested, actor_kind, actor_id, started_at, ended_at FROM ns_import_runs WHERE id = ?1";

/// `ORDER BY collection` follows the primary key, so no sort.
pub(super) const COLLECTIONS_SQL: &str = "SELECT collection, done, read, inserted, updated, unchanged, \
     skipped, conflicts, soft_deleted, written FROM ns_import_collections WHERE run_id = ?1 ORDER BY collection";

/// A primary-key range of one run; the `GROUP BY` sorts only that run's skip rows.
pub(super) const SKIP_COUNTS_SQL: &str = "SELECT collection, kind, reason, count(*) FROM ns_import_skips \
     WHERE run_id = ?1 GROUP BY collection, kind, reason ORDER BY collection, kind, reason";

/// Reads a run's report; `None` when there is no such run. The caller gives one transaction (a snapshot), as
/// the report is three statements.
pub(crate) async fn read(
    conn: &mut SqliteConnection,
    run: RunId,
) -> Result<Option<RunReport>, ImportError> {
    let Some(row) = sqlx::query_as::<_, RunRow>(RUN_SQL)
        .bind(run.get())
        .fetch_optional(&mut *conn)
        .await?
    else {
        return Ok(None);
    };
    let mut collections: Vec<CollectionReport> = sqlx::query_as(COLLECTIONS_SQL)
        .bind(run.get())
        .fetch_all(&mut *conn)
        .await?;
    let counts: Vec<(ImportCollection, SkipKind, SkipReason, i64)> =
        sqlx::query_as(SKIP_COUNTS_SQL)
            .bind(run.get())
            .fetch_all(&mut *conn)
            .await?;
    for (collection, kind, reason, count) in counts {
        let Some(report) = collections
            .iter_mut()
            .find(|report| report.collection == collection)
        else {
            // Skip rows are written with their batch's counters: a skip without its collection row is a bug.
            return Err(ImportError::Internal);
        };
        report.skips.push(SkipCount {
            kind,
            reason,
            count,
        });
    }
    let (Some(source), Some(actor)) = (
        ImportSource::from_stored(&row.source_kind),
        Actor::from_stored(&row.actor_kind, row.actor_id.as_deref()),
    ) else {
        tracing::error!(
            run = row.id,
            "import run has an undecodable source or actor"
        );
        return Err(ImportError::Internal);
    };
    Ok(Some(RunReport {
        run: RunId(row.id),
        source: source.as_str(),
        fidelity: row.fidelity,
        source_version: row.source_version,
        version_not_tested: !row.version_tested,
        actor: actor.into(),
        started_at: row.started_at,
        ended_at: row.ended_at,
        result: row.state,
        failure: row.failure,
        collections,
    }))
}

pub(super) const SKIPS_SQL: &str = "SELECT seq, collection, kind, reason, ns_id, position, field, detail \
     FROM ns_import_skips WHERE run_id = ?1 AND seq > ?2 ORDER BY seq LIMIT ?3";

/// Skip details after `after`, in `seq` order, at most `min(limit, MAX_SKIP_PAGE)`.
pub(crate) async fn skips(
    conn: &mut SqliteConnection,
    run: RunId,
    after: i64,
    limit: u16,
) -> Result<Vec<SkipRow>, sqlx::Error> {
    sqlx::query_as(SKIPS_SQL)
        .bind(run.get())
        .bind(after)
        .bind(limit.min(MAX_SKIP_PAGE))
        .fetch_all(conn)
        .await
}
