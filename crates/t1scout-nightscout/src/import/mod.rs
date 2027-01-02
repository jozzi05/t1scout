//! Migration import engine (#203, docs/migration/): run records, resume, recovery of an interrupted run, the end
//! of a run and its report. Batches (`write_batch`) arrive with the rest of the engine.
//!
//! A run is driven by calls: [`ImportEngine::start`] → batches → [`ImportRun::finish`]. One run at a time
//! (mig-run-003): the engine's one-permit semaphore in the process, and a partial unique index on the `running`
//! state in the database. Every transaction here is one [`WriteTx`] (`BEGIN IMMEDIATE`).
//!
//! Audit (mig-rep-040): one `import` entry per run, recorded by the run's first transaction that writes a
//! document, else by `finish` or `recover`, never twice (`ns_import_runs.audited`, read and then set inside that
//! transaction). A quiet run (a sync round) that wrote nothing records no entry and deletes its own run record.
//!
//! Logs carry the run id and error variant names only: never a document value, an `_id`, a checkpoint or the
//! source key (mig-rep-030, mig-rep-031).

mod report;
mod run;

#[cfg(test)]
mod explain_tests;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use serde::Serialize;
use sqlx::SqlitePool;
use t1scout_core::audit::AuditContext;
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::Clock;
use t1scout_core::db::{CommitError, ImportAudit, WriteTx};
use t1scout_core::glucose::GlucoseUnit;
use t1scout_core::import::ImportSource;
use t1scout_core::text::BoundedText;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};

pub(crate) use report::{RunReport, SkipRow};

/// The seven collections a run imports. Storage token: the snake-case name (`ns_import_*.collection`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, sqlx::Type, Serialize)]
#[sqlx(rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub(crate) enum ImportCollection {
    Entries,
    Treatments,
    Devicestatus,
    Profile,
    Food,
    Activity,
    Settings,
}

/// How faithfully the source shows documents (docs/migration/README.md, fidelity levels).
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type, Serialize)]
#[sqlx(rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub(crate) enum Fidelity {
    /// MongoDB or a mongoexport file: ids with their type, every field.
    Exact,
    /// The Nightscout API or a v1 JSON file.
    Api,
}

/// Which stamps a run writes, fixed at `start` (§4.3): the source's on the first run (mig-id-011), the clock's
/// afterwards (mig-id-012).
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub(crate) enum StampMode {
    Verbatim,
    Fresh,
}

/// `ns_import_runs.state`; the report's `result`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type, Serialize)]
#[sqlx(rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub(crate) enum RunState {
    Running,
    Complete,
    Cancelled,
    Failed,
}

/// Why a run failed: the source failures of mig-src-001 and the engine's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type, Serialize)]
#[sqlx(rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub(crate) enum FailureCause {
    Unreachable,
    NotNightscout,
    WrongCredential,
    NoPermission,
    UnsupportedFormat,
    /// The process stopped or the driver dropped the run without finishing it (set by `recover`).
    Interrupted,
    /// An engine or driver bug, e.g. `Complete` with a collection not done.
    Internal,
}

/// How the driver ends a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RunOutcome {
    Complete,
    Cancelled,
    Failed(FailureCause),
}

/// `ns_import_runs.id`: never reused (AUTOINCREMENT), so an audit target never names two runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub(crate) struct RunId(i64);

impl RunId {
    pub(crate) const fn get(self) -> i64 {
        self.0
    }
}

/// `ns_import_runs.site_units`: the source site's display units in Nightscout's spelling.
pub(crate) const fn site_units_token(units: GlucoseUnit) -> &'static str {
    match units {
        GlucoseUnit::MgDl => "mg/dl",
        GlucoseUnit::MmolL => "mmol",
    }
}

/// What a driver asks for when it starts a run. No `Debug`: `source_key` is never logged.
pub(crate) struct StartRun {
    pub(crate) source: ImportSource,
    pub(crate) fidelity: Fidelity,
    /// The source site's display units (mig-doc-030).
    pub(crate) site_units: GlucoseUnit,
    /// mig-src-007: text from the source, bounded; empty is stored as absent.
    pub(crate) source_version: Option<BoundedText<64>>,
    pub(crate) version_tested: bool,
    /// Digest of the source's identity, computed by the driver without credentials. Compared on resume (§4.4).
    /// Never logged or reported.
    pub(crate) source_key: [u8; 32],
    /// Continue from the checkpoints of the newest run (§4.4).
    pub(crate) resume: bool,
    /// A sync round: no audit entry and no run record unless a document changes (mig-rep-040).
    pub(crate) quiet: bool,
}

/// Errors of the import engine. `AlreadyRunning` and `NotResumable` are refusals the caller shows (logged at
/// `warn`); the others are internal errors (500, logged at `error` with the variant name and the SQLite code).
#[derive(Debug, thiserror::Error)]
pub(crate) enum ImportError {
    /// mig-run-003: another run holds the engine.
    #[error("an import run is already running")]
    AlreadyRunning,
    /// `resume: true` and the newest run is not a cancelled or failed run of the same source (§4.4).
    #[error("the previous import run cannot be resumed")]
    NotResumable,
    /// The run's record is no longer `running`.
    #[error("the import run has ended")]
    RunEnded,
    #[error("import storage failed")]
    Db(#[source] sqlx::Error),
    /// A stored row no Rust type decodes, or an invariant of the run record failed.
    #[error("import invariant failed")]
    Internal,
}

impl From<sqlx::Error> for ImportError {
    fn from(err: sqlx::Error) -> Self {
        Self::Db(err)
    }
}

impl From<CommitError> for ImportError {
    fn from(err: CommitError) -> Self {
        Self::Db(err.into_sqlx_error())
    }
}

impl ImportError {
    fn log(&self, message: &'static str, run: Option<RunId>) {
        let run = run.map(RunId::get);
        match self {
            Self::AlreadyRunning => tracing::warn!(variant = "AlreadyRunning", run, "{message}"),
            Self::NotResumable => tracing::warn!(variant = "NotResumable", run, "{message}"),
            Self::RunEnded => tracing::error!(variant = "RunEnded", run, "{message}"),
            Self::Db(err) => {
                let code = err.as_database_error().and_then(|e| e.code());
                tracing::error!(variant = "Db", code = code.as_deref(), run, "{message}");
            }
            Self::Internal => tracing::error!(variant = "Internal", run, "{message}"),
        }
    }
}

/// The live run's id and its cancel switch.
#[derive(Debug)]
struct LiveRun {
    id: RunId,
    cancel: watch::Sender<bool>,
}

/// The import engine. Cloneable; one per process, held by the application state.
#[derive(Debug, Clone)]
pub(crate) struct ImportEngine {
    pool: SqlitePool,
    clock: Clock,
    feed: ChangeFeed,
    /// One permit: held by the live [`ImportRun`], or by `recover` while it ends a stale row.
    permit: Arc<Semaphore>,
    /// Set after `start` commits, cleared when the [`ImportRun`] is dropped. Never held across an `.await`.
    live: Arc<Mutex<Option<LiveRun>>>,
}

impl ImportEngine {
    pub(crate) fn new(pool: SqlitePool, clock: Clock, feed: ChangeFeed) -> Self {
        Self {
            pool,
            clock,
            feed,
            permit: Arc::new(Semaphore::new(1)),
            live: Arc::new(Mutex::new(None)),
        }
    }

    /// Ends a `running` row that no live run owns (a crash, a dropped [`ImportRun`]) as `failed: interrupted`:
    /// records its audit entry if it has none (the run's actor, no client IP), or deletes the record of a quiet
    /// run that wrote nothing. Returns the recovered run. A live run is left alone (`Ok(None)`). Called by
    /// [`Self::start`] and once at boot. A stored actor no Rust type decodes is `Internal` and leaves the row
    /// `running`: no entry with a wrong actor, and every later `start` fails the same way until it is fixed.
    pub(crate) async fn recover(&self) -> Result<Option<RunId>, ImportError> {
        let Ok(_permit) = self.permit.try_acquire() else {
            return Ok(None);
        };
        self.recover_held().await
    }

    /// `recover` while the caller holds the permit.
    async fn recover_held(&self) -> Result<Option<RunId>, ImportError> {
        let stale = match self.read_running().await {
            Ok(Some(run::Stale::Decoded(stale))) => stale,
            Ok(None) => return Ok(None),
            Ok(Some(run::Stale::Undecodable(id))) => {
                let err = ImportError::Internal;
                err.log(
                    "import run recovery failed: undecodable source or actor",
                    Some(id),
                );
                return Err(err);
            }
            Err(err) => {
                let err = ImportError::from(err);
                err.log("import run recovery failed", None);
                return Err(err);
            }
        };
        let result = self.end_interrupted(stale).await;
        match &result {
            Ok(()) => tracing::info!(run = stale.id.get(), "interrupted import run recovered"),
            Err(err) => err.log("import run recovery failed", Some(stale.id)),
        }
        result.map(|()| Some(stale.id))
    }

    async fn read_running(&self) -> Result<Option<run::Stale>, sqlx::Error> {
        let mut conn = self.pool.acquire().await?;
        run::running(&mut conn).await
    }

    async fn end_interrupted(&self, stale: run::Running) -> Result<(), ImportError> {
        let ctx = AuditContext {
            actor: stale.actor,
            client_ip: None,
        };
        let now = self.clock.now();
        let mut tx = WriteTx::begin(&self.pool, self.feed.clone(), ctx, now).await?;
        // A dropped run's detached commit may have landed since the pooled read: decide on this read only.
        let guard = run::guard(&mut tx, stale.id)
            .await?
            .ok_or(ImportError::Internal)?;
        run::end(
            &mut tx,
            stale.id,
            RunState::Failed,
            Some(FailureCause::Interrupted),
            now,
        )
        .await?;
        settle(&mut tx, stale.id, stale.source, guard).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Starts a run. mig-run-003: `AlreadyRunning` while a run holds the engine. First recovers a stale
    /// `running` row (its own transaction, with that run's actor). `resume: true` continues the newest run
    /// record only if it is `cancelled` or `failed` with the same source kind, fidelity, site units and source
    /// key (else `NotResumable`, never a silent clean start): its checkpoints, `done` flags and stamp mode are
    /// copied, its counters are not. Otherwise the stamp mode is `verbatim` when nothing was ever imported and
    /// `fresh` after that. The new row carries `ctx`'s actor; the run's audit entry comes later (module docs).
    pub(crate) async fn start(
        &self,
        ctx: AuditContext,
        start: StartRun,
    ) -> Result<ImportRun, ImportError> {
        let permit = Arc::clone(&self.permit)
            .try_acquire_owned()
            .map_err(|_| ImportError::AlreadyRunning);
        let permit = match permit {
            Ok(permit) => permit,
            Err(err) => {
                err.log("import start refused", None);
                return Err(err);
            }
        };
        self.recover_held().await?;
        match self.start_held(ctx, start, permit).await {
            Ok(run) => {
                tracing::info!(run = run.id.get(), "import run started");
                Ok(run)
            }
            Err(err) => {
                err.log("import start failed", None);
                Err(err)
            }
        }
    }

    async fn start_held(
        &self,
        ctx: AuditContext,
        start: StartRun,
        permit: OwnedSemaphorePermit,
    ) -> Result<ImportRun, ImportError> {
        let now = self.clock.now();
        let mut tx = WriteTx::begin(&self.pool, self.feed.clone(), ctx, now).await?;
        let (stamp_mode, resumed) = if start.resume {
            let newest = run::newest(&mut tx).await?;
            match newest {
                Some(newest) if newest.resumable_by(&start) => (newest.stamp_mode, Some(newest.id)),
                _ => return Err(ImportError::NotResumable),
            }
        } else if run::ledger_empty(&mut tx).await? {
            (StampMode::Verbatim, None)
        } else {
            (StampMode::Fresh, None)
        };
        let id = run::insert(&mut tx, ctx, now, &start, stamp_mode).await?;
        let checkpoints = match resumed {
            Some(from) => run::copy_collections(&mut tx, id, from).await?,
            None => HashMap::new(),
        };
        tx.commit().await?;
        let (cancel, cancelled) = watch::channel(false);
        *self.live.lock().unwrap_or_else(PoisonError::into_inner) = Some(LiveRun { id, cancel });
        Ok(ImportRun {
            id,
            source: start.source,
            ctx,
            engine: self.clone(),
            checkpoints,
            cancelled,
            _permit: permit,
        })
    }

    /// Asks the live run to stop; `false` when `run` is not the live run.
    pub(crate) fn cancel(&self, run: RunId) -> bool {
        let live = self.live.lock().unwrap_or_else(PoisonError::into_inner);
        match live.as_ref() {
            Some(live) if live.id == run => {
                live.cancel.send_replace(true);
                true
            }
            _ => false,
        }
    }

    /// The report of `run`; `None` when there is no such run (or a quiet run deleted its record).
    pub(crate) async fn report(&self, run: RunId) -> Result<Option<RunReport>, ImportError> {
        let result = self.read_report(run).await;
        if let Err(err) = &result {
            err.log("import report read failed", Some(run));
        }
        result
    }

    /// Reads a report in one read transaction (a snapshot of the three statements).
    async fn read_report(&self, run: RunId) -> Result<Option<RunReport>, ImportError> {
        let mut tx = self.pool.begin().await?;
        let report = report::read(&mut tx, run).await?;
        tx.commit().await?;
        Ok(report)
    }

    /// Skip details of `run` after `seq = after`, in `seq` order; `limit` is capped at [`report::MAX_SKIP_PAGE`].
    pub(crate) async fn skips(
        &self,
        run: RunId,
        after: i64,
        limit: u16,
    ) -> Result<Vec<SkipRow>, ImportError> {
        let result = async {
            let mut conn = self.pool.acquire().await?;
            report::skips(&mut conn, run, after, limit).await
        }
        .await
        .map_err(ImportError::from);
        if let Err(err) = &result {
            err.log("import skips read failed", Some(run));
        }
        result
    }
}

/// The audit rule at the end of a run (finish and recover), on the guard read in this transaction: a quiet run
/// that wrote nothing deletes its record (collections and skip rows cascade) and records no entry; otherwise the
/// run's entry is recorded unless a batch already did.
async fn settle(
    tx: &mut WriteTx,
    run: RunId,
    source: ImportSource,
    guard: run::Guard,
) -> Result<(), ImportError> {
    if guard.drops_record() {
        run::delete(tx, run).await?;
        tx.set_import_audit(ImportAudit::Recorded);
    } else if guard.audited {
        tx.set_import_audit(ImportAudit::Recorded);
    } else {
        run::mark_audited(tx, run).await?;
        tx.set_import_audit(ImportAudit::Record {
            run: run.get(),
            source,
        });
    }
    Ok(())
}

/// The live run, owned by the task that drives the source. Not `Clone`; holds the engine's one permit until it
/// is finished or dropped. Dropped without [`Self::finish`], its record stays `running` until `recover`. `Debug`
/// shows the id only: checkpoints are never logged.
pub(crate) struct ImportRun {
    id: RunId,
    source: ImportSource,
    ctx: AuditContext,
    engine: ImportEngine,
    checkpoints: HashMap<ImportCollection, String>,
    cancelled: watch::Receiver<bool>,
    _permit: OwnedSemaphorePermit,
}

impl ImportRun {
    pub(crate) fn id(&self) -> RunId {
        self.id
    }

    /// Where the source resumes reading `collection` (`None`: from the start). Opaque to the engine.
    pub(crate) fn checkpoint(&self, collection: ImportCollection) -> Option<&str> {
        self.checkpoints.get(&collection).map(String::as_str)
    }

    /// Resolves once the owner cancels the run, for `select!` around source I/O.
    pub(crate) async fn cancelled(&mut self) {
        // The sender lives in the engine's live slot until this run is dropped, so `Err` (sender gone) cannot
        // happen while `self` exists; resolving then is the safe side (the driver stops).
        if self
            .cancelled
            .wait_for(|cancelled| *cancelled)
            .await
            .is_err()
        {
            tracing::debug!(run = self.id.get(), "import cancel switch closed");
        }
    }

    /// Ends the run in one transaction: state, end time and failure cause, and the audit rule of [`settle`].
    /// `Complete` while a collection of this run is not `done` is stored as `failed: internal`: a driver bug must
    /// not make an import look finished. Returns the report; for a quiet run without writes, whose record is
    /// deleted, the report is read inside the transaction before the delete.
    pub(crate) async fn finish(self, outcome: RunOutcome) -> Result<RunReport, ImportError> {
        let result = self.finish_inner(outcome).await;
        match &result {
            Ok(report) => {
                tracing::info!(run = self.id.get(), result = ?report.result, "import run ended")
            }
            Err(err) => err.log("import finish failed", Some(self.id)),
        }
        result
    }

    async fn finish_inner(&self, outcome: RunOutcome) -> Result<RunReport, ImportError> {
        let engine = &self.engine;
        let now = engine.clock.now();
        let mut tx = WriteTx::begin(&engine.pool, engine.feed.clone(), self.ctx, now).await?;
        let guard = run::guard(&mut tx, self.id)
            .await?
            .ok_or(ImportError::RunEnded)?;
        let (state, failure) = match outcome {
            RunOutcome::Complete if run::has_unfinished(&mut tx, self.id).await? => {
                (RunState::Failed, Some(FailureCause::Internal))
            }
            RunOutcome::Complete => (RunState::Complete, None),
            RunOutcome::Cancelled => (RunState::Cancelled, None),
            RunOutcome::Failed(cause) => (RunState::Failed, Some(cause)),
        };
        run::end(&mut tx, self.id, state, failure, now).await?;
        // A quiet run's record is about to go: read its (small) report first. Any other report is read after
        // COMMIT, so the skip GROUP BY never holds the write lock.
        let kept_report = if guard.drops_record() {
            Some(
                report::read(&mut tx, self.id)
                    .await?
                    .ok_or(ImportError::Internal)?,
            )
        } else {
            None
        };
        settle(&mut tx, self.id, self.source, guard).await?;
        tx.commit().await?;
        match kept_report {
            Some(report) => Ok(report),
            None => engine
                .read_report(self.id)
                .await?
                .ok_or(ImportError::Internal),
        }
    }
}

impl std::fmt::Debug for ImportRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImportRun")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl Drop for ImportRun {
    fn drop(&mut self) {
        let mut live = self
            .engine
            .live
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if live.as_ref().is_some_and(|live| live.id == self.id) {
            *live = None;
        }
    }
}
