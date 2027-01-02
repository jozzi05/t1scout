//! Run rows: `ns_import_runs` and the counters and checkpoints of `ns_import_collections`. Plain statements on one
//! connection; the caller owns the transaction. Every statement is by primary key, except the running-row lookup
//! (the partial unique index) and "ledger empty" (an `EXISTS` that stops at the first row); see `explain_tests`.

use std::collections::HashMap;

use sqlx::SqliteConnection;
use t1scout_core::audit::{Actor, AuditContext};
use t1scout_core::import::ImportSource;
use t1scout_core::text::BoundedText;
use t1scout_core::time::EpochMillis;

use super::{
    FailureCause, Fidelity, ImportCollection, ImportError, RunId, RunState, StampMode, StartRun,
    site_units_token,
};

/// Longest checkpoint a source may hand over (the column CHECK).
pub(crate) const MAX_CHECKPOINT_CHARS: usize = 1_024;
pub(crate) type Checkpoint = BoundedText<MAX_CHECKPOINT_CHARS>;

/// What the guard reads inside a transaction of the run, before anything of it is updated (§5 read-then-set).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Guard {
    /// The run's one `import` audit entry exists.
    pub(crate) audited: bool,
    pub(crate) quiet: bool,
    /// Documents the run wrote, over every collection.
    pub(crate) written: i64,
}

impl Guard {
    /// A quiet run (a sync round) that wrote nothing keeps no record (mig-rep-001, mig-rep-040).
    pub(crate) fn drops_record(self) -> bool {
        self.quiet && self.written == 0
    }
}

pub(super) const GUARD_SQL: &str = "SELECT r.audited, r.quiet, \
     (SELECT coalesce(sum(c.written), 0) FROM ns_import_collections c WHERE c.run_id = r.id) \
     FROM ns_import_runs r WHERE r.id = ?1 AND r.state = 'running'";

/// `None` when the run is not `running` (ended, recovered or deleted).
pub(crate) async fn guard(
    conn: &mut SqliteConnection,
    run: RunId,
) -> Result<Option<Guard>, sqlx::Error> {
    let row: Option<(bool, bool, i64)> = sqlx::query_as(GUARD_SQL)
        .bind(run.get())
        .fetch_optional(conn)
        .await?;
    Ok(row.map(|(audited, quiet, written)| Guard {
        audited,
        quiet,
        written,
    }))
}

pub(super) const MARK_AUDITED_SQL: &str =
    "UPDATE ns_import_runs SET audited = 1 WHERE id = ?1 AND audited = 0";

/// Sets `audited` in the transaction that records the run's entry. The guard must have read `audited = 0` in the
/// same transaction; a row that does not change is an invariant failure and the caller rolls back.
pub(crate) async fn mark_audited(
    conn: &mut SqliteConnection,
    run: RunId,
) -> Result<(), ImportError> {
    let affected = sqlx::query(MARK_AUDITED_SQL)
        .bind(run.get())
        .execute(conn)
        .await?
        .rows_affected();
    if affected == 1 {
        Ok(())
    } else {
        Err(ImportError::Internal)
    }
}

/// The running row `recover` ends: its id and what the audit entry needs. The actor never changes after `start`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Running {
    pub(crate) id: RunId,
    pub(crate) source: ImportSource,
    pub(crate) actor: Actor,
}

pub(super) const RUNNING_SQL: &str = "SELECT id, source_kind, actor_kind, actor_id FROM ns_import_runs \
     WHERE state = 'running'";

/// The `running` row `recover` found.
pub(crate) enum Stale {
    Decoded(Running),
    /// A stored source or actor no Rust type decodes (a `user` actor): the caller fails with `Internal`.
    Undecodable(RunId),
}

/// The one `running` row, if any.
pub(crate) async fn running(conn: &mut SqliteConnection) -> Result<Option<Stale>, sqlx::Error> {
    let row: Option<(i64, String, String, Option<Vec<u8>>)> =
        sqlx::query_as(RUNNING_SQL).fetch_optional(conn).await?;
    Ok(row.map(|(id, source, actor_kind, actor_id)| {
        let source = ImportSource::from_stored(&source);
        let actor = Actor::from_stored(&actor_kind, actor_id.as_deref());
        match (source, actor) {
            (Some(source), Some(actor)) => Stale::Decoded(Running {
                id: RunId(id),
                source,
                actor,
            }),
            _ => Stale::Undecodable(RunId(id)),
        }
    }))
}

/// The newest run record, as `start { resume: true }` compares it (§4.4). No `Debug`: it holds the source key.
#[derive(sqlx::FromRow)]
pub(crate) struct Newest {
    pub(crate) id: i64,
    pub(crate) state: RunState,
    pub(crate) source_kind: String,
    pub(crate) fidelity: Fidelity,
    pub(crate) site_units: String,
    pub(crate) source_key: Vec<u8>,
    pub(crate) stamp_mode: StampMode,
}

impl Newest {
    /// Only a `cancelled` or `failed` run of the same source, fidelity, units and source key can be continued:
    /// another source's checkpoint would make the driver skip documents nobody reads or reports.
    pub(crate) fn resumable_by(&self, start: &StartRun) -> bool {
        matches!(self.state, RunState::Cancelled | RunState::Failed)
            && self.source_kind == start.source.as_str()
            && self.fidelity == start.fidelity
            && self.site_units == site_units_token(start.site_units)
            && self.source_key == start.source_key
    }
}

pub(super) const NEWEST_SQL: &str = "SELECT id, state, source_kind, fidelity, site_units, source_key, \
     stamp_mode FROM ns_import_runs WHERE id = (SELECT max(id) FROM ns_import_runs)";

pub(crate) async fn newest(conn: &mut SqliteConnection) -> Result<Option<Newest>, sqlx::Error> {
    sqlx::query_as(NEWEST_SQL).fetch_optional(conn).await
}

/// `EXISTS` stops at the first row: O(1) whatever the ledger's size.
pub(super) const LEDGER_EMPTY_SQL: &str = "SELECT NOT EXISTS (SELECT 1 FROM ns_import_documents)";

/// Nothing was ever imported: a new run keeps the source stamps (mig-id-011).
pub(crate) async fn ledger_empty(conn: &mut SqliteConnection) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(LEDGER_EMPTY_SQL).fetch_one(conn).await
}

pub(super) const INSERT_SQL: &str = "INSERT INTO ns_import_runs (state, source_kind, source_key, fidelity, \
     stamp_mode, site_units, source_version, version_tested, quiet, actor_kind, actor_id, started_at) \
     VALUES ('running', ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) RETURNING id";

/// Inserts the `running` row with the caller's actor. An empty source version is stored as absent (the column
/// CHECK refuses `''`; the bound is the type's).
pub(crate) async fn insert(
    conn: &mut SqliteConnection,
    ctx: AuditContext,
    now: EpochMillis,
    start: &StartRun,
    stamp_mode: StampMode,
) -> Result<RunId, sqlx::Error> {
    let version = start
        .source_version
        .as_ref()
        .map(BoundedText::as_str)
        .filter(|version| !version.is_empty());
    let id: i64 = sqlx::query_scalar(INSERT_SQL)
        .bind(start.source.as_str())
        .bind(start.source_key.as_slice())
        .bind(start.fidelity)
        .bind(stamp_mode)
        .bind(site_units_token(start.site_units))
        .bind(version)
        .bind(start.version_tested)
        .bind(start.quiet)
        .bind(ctx.actor.as_str())
        .bind(ctx.actor.actor_id().map(|id| id.as_bytes().to_vec()))
        .bind(now.get())
        .fetch_one(conn)
        .await?;
    Ok(RunId(id))
}

pub(super) const COPY_SQL: &str = "INSERT INTO ns_import_collections (run_id, collection, checkpoint, done) \
     SELECT ?1, collection, checkpoint, done FROM ns_import_collections WHERE run_id = ?2 \
     RETURNING collection, checkpoint";

/// Copies checkpoints and `done` (not the counters) of the resumed run into the new one, and returns the
/// checkpoints the driver continues from.
pub(crate) async fn copy_collections(
    conn: &mut SqliteConnection,
    run: RunId,
    from: i64,
) -> Result<HashMap<ImportCollection, String>, sqlx::Error> {
    let rows: Vec<(ImportCollection, Option<String>)> = sqlx::query_as(COPY_SQL)
        .bind(run.get())
        .bind(from)
        .fetch_all(conn)
        .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(collection, checkpoint)| checkpoint.map(|c| (collection, c)))
        .collect())
}

pub(super) const UNFINISHED_SQL: &str =
    "SELECT EXISTS (SELECT 1 FROM ns_import_collections WHERE run_id = ?1 AND done = 0)";

/// A collection this run started (or carried over from the resumed run) is not `done`.
pub(crate) async fn has_unfinished(
    conn: &mut SqliteConnection,
    run: RunId,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(UNFINISHED_SQL)
        .bind(run.get())
        .fetch_one(conn)
        .await
}

pub(super) const END_SQL: &str = "UPDATE ns_import_runs SET state = ?2, failure = ?3, ended_at = ?4 \
     WHERE id = ?1 AND state = 'running'";

/// Ends a `running` row. The guard read it in the same transaction, so a row that does not change is an
/// invariant failure.
pub(crate) async fn end(
    conn: &mut SqliteConnection,
    run: RunId,
    state: RunState,
    failure: Option<FailureCause>,
    now: EpochMillis,
) -> Result<(), ImportError> {
    if state == RunState::Running || (state == RunState::Failed) != failure.is_some() {
        return Err(ImportError::Internal);
    }
    let affected = sqlx::query(END_SQL)
        .bind(run.get())
        .bind(state)
        .bind(failure)
        .bind(now.get())
        .execute(conn)
        .await?
        .rows_affected();
    if affected == 1 {
        Ok(())
    } else {
        Err(ImportError::Internal)
    }
}

pub(super) const DELETE_SQL: &str = "DELETE FROM ns_import_runs WHERE id = ?1";

/// Deletes a run record; its collections and skip rows cascade.
pub(crate) async fn delete(conn: &mut SqliteConnection, run: RunId) -> Result<(), sqlx::Error> {
    sqlx::query(DELETE_SQL)
        .bind(run.get())
        .execute(conn)
        .await?;
    Ok(())
}

/// Outcome counts of one batch of one collection (mig-rep-011). `read` is their sum, so the table's sum CHECK
/// holds by construction.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct BatchCounts {
    pub(crate) inserted: u32,
    pub(crate) updated: u32,
    pub(crate) unchanged: u32,
    pub(crate) skipped: u32,
    pub(crate) conflicts: u32,
    /// Among the documents written.
    pub(crate) soft_deleted: u32,
    /// Documents written: inserted, updated and promoted twins.
    pub(crate) written: u32,
}

impl BatchCounts {
    pub(crate) fn read(&self) -> i64 {
        [
            self.inserted,
            self.updated,
            self.unchanged,
            self.skipped,
            self.conflicts,
        ]
        .into_iter()
        .map(i64::from)
        .sum()
    }
}

pub(super) const ADD_COUNTS_SQL: &str = "INSERT INTO ns_import_collections (run_id, collection, checkpoint, \
     done, read, inserted, updated, unchanged, skipped, conflicts, soft_deleted, written) \
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12) \
     ON CONFLICT (run_id, collection) DO UPDATE SET checkpoint = excluded.checkpoint, done = excluded.done, \
     read = read + excluded.read, inserted = inserted + excluded.inserted, \
     updated = updated + excluded.updated, unchanged = unchanged + excluded.unchanged, \
     skipped = skipped + excluded.skipped, conflicts = conflicts + excluded.conflicts, \
     soft_deleted = soft_deleted + excluded.soft_deleted, written = written + excluded.written";

/// Adds one batch's counts and sets the collection's checkpoint and `done`, in the batch's transaction, so the
/// checkpoint never runs ahead of or behind the data it describes (§4.4).
pub(crate) async fn add_counts(
    conn: &mut SqliteConnection,
    run: RunId,
    collection: ImportCollection,
    counts: &BatchCounts,
    checkpoint: Option<&Checkpoint>,
    done: bool,
) -> Result<(), sqlx::Error> {
    sqlx::query(ADD_COUNTS_SQL)
        .bind(run.get())
        .bind(collection)
        .bind(checkpoint.map(BoundedText::as_str))
        .bind(done)
        .bind(counts.read())
        .bind(counts.inserted)
        .bind(counts.updated)
        .bind(counts.unchanged)
        .bind(counts.skipped)
        .bind(counts.conflicts)
        .bind(counts.soft_deleted)
        .bind(counts.written)
        .execute(conn)
        .await?;
    Ok(())
}
