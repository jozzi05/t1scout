//! Run store, resume, recover, finish and report. Batches are put in place with the same per-batch statements
//! `write_batch` uses (`batch` below), since that arrives later.

use std::net::{IpAddr, Ipv4Addr};

use sqlx::Row;
use t1scout_core::audit::{Actor, AuditContext};
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::Clock;
use t1scout_core::db::{ImportAudit, WriteTx};
use t1scout_core::glucose::GlucoseUnit;
use t1scout_core::id::IdSource;
use t1scout_core::import::ImportSource;
use t1scout_core::test_db::{self, TestDb};
use t1scout_core::text::BoundedText;
use t1scout_core::time::EpochMillis;

use super::report::{CollectionReport, MAX_SKIP_PAGE, NewSkip, SkipCount, SkipKind, SkipReason};
use super::run::{self, BatchCounts, Checkpoint};
use super::*;

const T: i64 = 1_768_464_000_000;
const KEY: [u8; 32] = [7; 32];
const IP: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10));

struct Fx {
    db: TestDb,
    clock: Clock,
    engine: ImportEngine,
}

async fn fx() -> Fx {
    let db = test_db::open().await;
    let clock = Clock::fixed(EpochMillis::new(T));
    let engine = ImportEngine::new(db.pool.clone(), clock.clone(), ChangeFeed::new());
    Fx { db, clock, engine }
}

impl Fx {
    async fn scalar(&self, sql: &'static str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(&self.db.pool)
            .await
            .expect("scalar")
    }

    async fn run_row(&self, run: RunId) -> sqlx::sqlite::SqliteRow {
        sqlx::query(
            "SELECT state, failure, ended_at, stamp_mode, audited, actor_kind, actor_id, source_version
             FROM ns_import_runs WHERE id = ?",
        )
        .bind(run.get())
        .fetch_one(&self.db.pool)
        .await
        .expect("run row")
    }

    async fn state(&self, run: RunId) -> (String, Option<String>) {
        let row = self.run_row(run).await;
        (row.get("state"), row.get("failure"))
    }

    async fn run_exists(&self, run: RunId) -> bool {
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM ns_import_runs WHERE id = ?)")
            .bind(run.get())
            .fetch_one(&self.db.pool)
            .await
            .expect("exists")
    }

    /// `(actor_kind, actor_id, client_ip, target)` of every `import` audit row.
    async fn import_audits(&self) -> Vec<(String, Option<Vec<u8>>, Option<String>, String)> {
        sqlx::query_as(
            "SELECT actor_kind, actor_id, client_ip, target FROM audit_log WHERE action = 'import' ORDER BY id",
        )
        .fetch_all(&self.db.pool)
        .await
        .expect("audit rows")
    }

    /// Puts a ledger row in place: something was imported before.
    async fn seed_ledger(&self) {
        sqlx::query(
            "INSERT INTO ns_import_documents (collection, id_key, ns_id, id_kind, core_id, fingerprint, written_run)
             VALUES ('entries', 'aa', 'aa', 1, zeroblob(16), zeroblob(32), 1)",
        )
        .execute(&self.db.pool)
        .await
        .expect("seed ledger");
    }

    /// One batch as `write_batch` commits it, by the runs' token actor: guard, counters and checkpoint, skip rows, and the run's audit entry
    /// when the batch writes a document and none exists yet (§5).
    async fn batch(
        &self,
        run: RunId,
        collection: ImportCollection,
        counts: BatchCounts,
        checkpoint: Option<&str>,
        done: bool,
        skips: &[NewSkip],
    ) {
        let mut tx = WriteTx::begin(
            &self.db.pool,
            ChangeFeed::new(),
            token_ctx(),
            self.clock.now(),
        )
        .await
        .expect("begin");
        let guard = run::guard(&mut tx, run)
            .await
            .expect("guard")
            .expect("running");
        let checkpoint = checkpoint.map(|c| Checkpoint::new(c.to_owned()).expect("checkpoint"));
        run::add_counts(&mut tx, run, collection, &counts, checkpoint.as_ref(), done)
            .await
            .expect("counts");
        report::insert_skips(&mut tx, run, skips)
            .await
            .expect("skips");
        if counts.written > 0 && !guard.audited {
            run::mark_audited(&mut tx, run).await.expect("audited");
            tx.set_import_audit(ImportAudit::Record {
                run: run.get(),
                source: ImportSource::MongoDb,
            });
        } else {
            tx.set_import_audit(ImportAudit::Recorded);
        }
        tx.commit().await.expect("commit");
    }
}

/// The columns `start` sets, as `start_creates_a_running_row_with_the_actor` reads them.
type StartedRow = (
    String,
    String,
    Vec<u8>,
    String,
    String,
    String,
    i64,
    i64,
    String,
    Vec<u8>,
    i64,
    i64,
);

fn token_ctx() -> AuditContext {
    AuditContext {
        actor: Actor::Token(IdSource::sequence(T as u64, 900).next_id()),
        client_ip: Some(IP),
    }
}

fn start_run() -> StartRun {
    StartRun {
        source: ImportSource::MongoDb,
        fidelity: Fidelity::Exact,
        site_units: GlucoseUnit::MmolL,
        source_version: Some(BoundedText::new("15.0.9".to_owned()).expect("version")),
        version_tested: true,
        source_key: KEY,
        resume: false,
        quiet: false,
    }
}

fn resume_run() -> StartRun {
    StartRun {
        resume: true,
        ..start_run()
    }
}

fn quiet_run() -> StartRun {
    StartRun {
        source: ImportSource::Api,
        fidelity: Fidelity::Api,
        quiet: true,
        ..start_run()
    }
}

fn written(n: u32) -> BatchCounts {
    BatchCounts {
        inserted: n,
        written: n,
        ..BatchCounts::default()
    }
}

fn unchanged(n: u32) -> BatchCounts {
    BatchCounts {
        unchanged: n,
        ..BatchCounts::default()
    }
}

fn skip(reason: SkipReason, position: u64) -> NewSkip {
    NewSkip {
        collection: ImportCollection::Entries,
        kind: SkipKind::Skip,
        reason,
        ns_id: Some(BoundedText::new(format!("{position:024x}")).expect("id")),
        position,
        field: None,
        detail: None,
    }
}

// ---- schema -------------------------------------------------------------------------------------------------

#[tokio::test]
async fn tables_are_strict_and_without_rowid_where_stated() {
    let fx = fx().await;
    let rows: Vec<(String, bool, bool)> = sqlx::query_as(
        "SELECT name, strict, wr FROM pragma_table_list WHERE name LIKE 'ns_import_%' ORDER BY name",
    )
    .fetch_all(&fx.db.pool)
    .await
    .expect("table list");
    assert_eq!(
        rows,
        vec![
            ("ns_import_collections".to_owned(), true, true),
            ("ns_import_documents".to_owned(), true, true),
            ("ns_import_runs".to_owned(), true, false),
            ("ns_import_skips".to_owned(), true, true),
        ]
    );
    fx.db.close().await;
}

async fn rejects(fx: &Fx, sql: &'static str) -> bool {
    let err = sqlx::query(sql).execute(&fx.db.pool).await.expect_err(sql);
    err.as_database_error()
        .is_some_and(|e| e.is_check_violation() || e.is_unique_violation())
}

const RUN_COLUMNS: &str = "INSERT INTO ns_import_runs (state, failure, source_kind, source_key, fidelity, \
     stamp_mode, site_units, version_tested, quiet, actor_kind, actor_id, started_at, ended_at) VALUES ";

#[tokio::test]
async fn run_checks_reject_their_counter_examples() {
    let fx = fx().await;
    // The valid shape, then one broken column at a time.
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "{RUN_COLUMNS}('complete', NULL, 'api', zeroblob(32), 'api', 'fresh', 'mmol', 1, 0, 'system', NULL, 1, 2)"
    )))
    .execute(&fx.db.pool)
    .await
    .expect("valid row");
    for sql in [
        // running with an end time, ended without one
        "INSERT INTO ns_import_runs (state, source_kind, source_key, fidelity, stamp_mode, site_units, version_tested, quiet, actor_kind, started_at, ended_at) VALUES ('running', 'api', zeroblob(32), 'api', 'fresh', 'mmol', 1, 0, 'system', 1, 2)",
        "INSERT INTO ns_import_runs (state, source_kind, source_key, fidelity, stamp_mode, site_units, version_tested, quiet, actor_kind, started_at) VALUES ('complete', 'api', zeroblob(32), 'api', 'fresh', 'mmol', 1, 0, 'system', 1)",
        // failed without a cause, a cause on a run that did not fail
        "INSERT INTO ns_import_runs (state, source_kind, source_key, fidelity, stamp_mode, site_units, version_tested, quiet, actor_kind, started_at, ended_at) VALUES ('failed', 'api', zeroblob(32), 'api', 'fresh', 'mmol', 1, 0, 'system', 1, 2)",
        "INSERT INTO ns_import_runs (state, failure, source_kind, source_key, fidelity, stamp_mode, site_units, version_tested, quiet, actor_kind, started_at, ended_at) VALUES ('complete', 'internal', 'api', zeroblob(32), 'api', 'fresh', 'mmol', 1, 0, 'system', 1, 2)",
        // source key of 31 bytes
        "INSERT INTO ns_import_runs (state, source_kind, source_key, fidelity, stamp_mode, site_units, version_tested, quiet, actor_kind, started_at, ended_at) VALUES ('complete', 'api', zeroblob(31), 'api', 'fresh', 'mmol', 1, 0, 'system', 1, 2)",
        // empty source version
        "INSERT INTO ns_import_runs (state, source_kind, source_key, fidelity, stamp_mode, site_units, source_version, version_tested, quiet, actor_kind, started_at, ended_at) VALUES ('complete', 'api', zeroblob(32), 'api', 'fresh', 'mmol', '', 1, 0, 'system', 1, 2)",
        // a token without its id, a system actor with one
        "INSERT INTO ns_import_runs (state, source_kind, source_key, fidelity, stamp_mode, site_units, version_tested, quiet, actor_kind, started_at, ended_at) VALUES ('complete', 'api', zeroblob(32), 'api', 'fresh', 'mmol', 1, 0, 'token', 1, 2)",
        "INSERT INTO ns_import_runs (state, source_kind, source_key, fidelity, stamp_mode, site_units, version_tested, quiet, actor_kind, actor_id, started_at, ended_at) VALUES ('complete', 'api', zeroblob(32), 'api', 'fresh', 'mmol', 1, 0, 'system', zeroblob(16), 1, 2)",
    ] {
        assert!(rejects(&fx, sql).await, "{sql}");
    }
    fx.db.close().await;
}

#[tokio::test]
async fn partial_unique_index_rejects_a_second_running_row() {
    let fx = fx().await;
    let _run = fx
        .engine
        .start(token_ctx(), start_run())
        .await
        .expect("start");
    assert!(
        rejects(
            &fx,
            "INSERT INTO ns_import_runs (state, source_kind, source_key, fidelity, stamp_mode, site_units, version_tested, quiet, actor_kind, started_at) VALUES ('running', 'api', zeroblob(32), 'api', 'fresh', 'mmol', 1, 0, 'system', 1)",
        )
        .await
    );
    fx.db.close().await;
}

#[tokio::test]
async fn collection_skip_and_ledger_checks_reject_their_counter_examples() {
    let fx = fx().await;
    let run = fx
        .engine
        .start(token_ctx(), start_run())
        .await
        .expect("start");
    let id = run.id().get();
    let good = format!(
        "INSERT INTO ns_import_collections (run_id, collection, read, inserted) VALUES ({id}, 'food', 1, 1)"
    );
    sqlx::query(sqlx::AssertSqlSafe(good))
        .execute(&fx.db.pool)
        .await
        .expect("valid counters");
    let cases = [
        // counter sum
        format!("INSERT INTO ns_import_collections (run_id, collection, read, inserted) VALUES ({id}, 'entries', 2, 1)"),
        // checkpoint of 1 025 characters
        format!("INSERT INTO ns_import_collections (run_id, collection, checkpoint) VALUES ({id}, 'profile', printf('%1025s', 'x'))"),
        // skip: empty _id, negative position, unknown reason
        format!("INSERT INTO ns_import_skips (run_id, seq, collection, kind, reason, ns_id, position) VALUES ({id}, 1, 'entries', 'skip', 'missing_id', '', 0)"),
        format!("INSERT INTO ns_import_skips (run_id, seq, collection, kind, reason, position) VALUES ({id}, 1, 'entries', 'skip', 'missing_id', -1)"),
        format!("INSERT INTO ns_import_skips (run_id, seq, collection, kind, reason, position) VALUES ({id}, 1, 'entries', 'skip', 'other', 0)"),
        // ledger: empty key, fingerprint of 31 bytes, twin id without its kind and fingerprint
        "INSERT INTO ns_import_documents (collection, id_key, ns_id, id_kind, core_id, fingerprint, written_run) VALUES ('entries', '', 'a', 1, zeroblob(16), zeroblob(32), 1)".to_owned(),
        "INSERT INTO ns_import_documents (collection, id_key, ns_id, id_kind, core_id, fingerprint, written_run) VALUES ('entries', 'a', 'a', 1, zeroblob(16), zeroblob(31), 1)".to_owned(),
        "INSERT INTO ns_import_documents (collection, id_key, ns_id, id_kind, twin_ns_id, core_id, fingerprint, written_run) VALUES ('entries', 'a', 'a', 1, 'b', zeroblob(16), zeroblob(32), 1)".to_owned(),
        "INSERT INTO ns_import_documents (collection, id_key, ns_id, id_kind, twin_ns_id, twin_id_kind, twin_fingerprint, core_id, fingerprint, written_run) VALUES ('entries', 'a', 'a', 1, 'b', 1, zeroblob(31), zeroblob(16), zeroblob(32), 1)".to_owned(),
    ];
    for sql in cases {
        let err = sqlx::query(sqlx::AssertSqlSafe(sql.clone()))
            .execute(&fx.db.pool)
            .await
            .expect_err(&sql);
        assert!(
            err.as_database_error()
                .is_some_and(|e| e.is_check_violation()),
            "{sql}: {err}"
        );
    }
    drop(run);
    fx.db.close().await;
}

#[test]
fn rust_rejects_what_the_checks_reject() {
    // Checkpoints and source versions are bounded by their types.
    assert!(Checkpoint::new("x".repeat(1_025)).is_err());
    assert!(Checkpoint::new("x".repeat(1_024)).is_ok());
    assert!(BoundedText::<64>::new("x".repeat(65)).is_err());
    // `read` is the sum of the outcome counts, so the sum CHECK holds by construction.
    let counts = BatchCounts {
        inserted: 1,
        updated: 2,
        unchanged: 3,
        skipped: 4,
        conflicts: 5,
        soft_deleted: 1,
        written: 3,
    };
    assert_eq!(counts.read(), 15);
}

#[tokio::test]
async fn invalid_skip_rows_are_refused_before_sql() {
    let fx = fx().await;
    let run = fx
        .engine
        .start(token_ctx(), start_run())
        .await
        .expect("start");
    let empty_id = NewSkip {
        ns_id: Some(BoundedText::new(String::new()).expect("id")),
        ..skip(SkipReason::MissingId, 0)
    };
    let far = NewSkip {
        position: u64::MAX,
        ..skip(SkipReason::MissingId, 0)
    };
    let long_field = NewSkip {
        field: Some(
            "fieldfieldfieldfieldfieldfieldfieldfieldfieldfieldfieldfieldfieldfieldfieldfieldfieldfieldfieldfieldfieldfieldfieldfieldfieldfield",
        ),
        ..skip(SkipReason::UncastableField, 0)
    };
    for bad in [empty_id, far, long_field] {
        let mut conn = fx.db.pool.acquire().await.expect("conn");
        let err = report::insert_skips(&mut conn, run.id(), &[skip(SkipReason::NotJson, 1), bad])
            .await
            .expect_err("refused");
        assert!(matches!(err, ImportError::Internal));
    }
    assert_eq!(fx.scalar("SELECT count(*) FROM ns_import_skips").await, 0);
    drop(run);
    fx.db.close().await;
}

// ---- start --------------------------------------------------------------------------------------------------

#[tokio::test]
async fn start_creates_a_running_row_with_the_actor() {
    let fx = fx().await;
    let ctx = token_ctx();
    let run = fx.engine.start(ctx, start_run()).await.expect("start");
    let row: StartedRow =
        sqlx::query_as(
            "SELECT state, source_kind, source_key, fidelity, site_units, source_version, version_tested, quiet,
                    actor_kind, actor_id, started_at, audited
             FROM ns_import_runs WHERE id = ? AND ended_at IS NULL AND failure IS NULL",
        )
        .bind(run.id().get())
        .fetch_one(&fx.db.pool)
        .await
        .expect("row");
    let token = ctx.actor.actor_id().expect("token").as_bytes().to_vec();
    assert_eq!(
        row,
        (
            "running".to_owned(),
            "mongodb".to_owned(),
            KEY.to_vec(),
            "exact".to_owned(),
            "mmol".to_owned(),
            "15.0.9".to_owned(),
            1,
            0,
            "token".to_owned(),
            token,
            T,
            0
        )
    );
    assert_eq!(run.checkpoint(ImportCollection::Entries), None);
    // Starting writes no audit entry: it comes with the first write or the end of the run.
    assert!(fx.import_audits().await.is_empty());
    drop(run);
    fx.db.close().await;
}

#[tokio::test]
async fn start_stores_an_empty_source_version_as_absent() {
    let fx = fx().await;
    let start = StartRun {
        source_version: Some(BoundedText::new(String::new()).expect("empty")),
        ..start_run()
    };
    let run = fx.engine.start(token_ctx(), start).await.expect("start");
    let version: Option<String> = fx.run_row(run.id()).await.get("source_version");
    assert_eq!(version, None);
    drop(run);
    fx.db.close().await;
}

#[tokio::test]
async fn start_is_verbatim_with_an_empty_ledger() {
    let fx = fx().await;
    let run = fx
        .engine
        .start(token_ctx(), start_run())
        .await
        .expect("start");
    let mode: String = fx.run_row(run.id()).await.get("stamp_mode");
    assert_eq!(mode, "verbatim");
    drop(run);
    fx.db.close().await;
}

#[tokio::test]
async fn start_is_fresh_with_a_non_empty_ledger() {
    let fx = fx().await;
    fx.seed_ledger().await;
    let run = fx
        .engine
        .start(token_ctx(), start_run())
        .await
        .expect("start");
    let mode: String = fx.run_row(run.id()).await.get("stamp_mode");
    assert_eq!(mode, "fresh");
    drop(run);
    fx.db.close().await;
}

#[tokio::test]
async fn start_after_a_cancelled_first_run_without_resume_is_fresh() {
    let fx = fx().await;
    let first = fx
        .engine
        .start(token_ctx(), start_run())
        .await
        .expect("first");
    let first_id = first.id();
    fx.seed_ledger().await; // the first run wrote documents before it was cancelled
    first.finish(RunOutcome::Cancelled).await.expect("finish");
    let second = fx
        .engine
        .start(token_ctx(), start_run())
        .await
        .expect("second");
    let first_mode: String = fx.run_row(first_id).await.get("stamp_mode");
    let second_mode: String = fx.run_row(second.id()).await.get("stamp_mode");
    assert_eq!(
        (first_mode.as_str(), second_mode.as_str()),
        ("verbatim", "fresh")
    );
    drop(second);
    fx.db.close().await;
}

#[tokio::test]
async fn second_start_is_already_running() {
    let fx = fx().await;
    let run = fx
        .engine
        .start(token_ctx(), start_run())
        .await
        .expect("start");
    let err = fx
        .engine
        .start(token_ctx(), start_run())
        .await
        .expect_err("refused");
    assert!(matches!(err, ImportError::AlreadyRunning));
    assert_eq!(fx.scalar("SELECT count(*) FROM ns_import_runs").await, 1);
    drop(run);
    fx.db.close().await;
}

// ---- resume -------------------------------------------------------------------------------------------------

#[tokio::test]
async fn resume_copies_checkpoints_done_and_stamp_mode_not_counters() {
    let fx = fx().await;
    let ctx = token_ctx();
    let first = fx.engine.start(ctx, start_run()).await.expect("first");
    let first_id = first.id();
    fx.batch(
        first_id,
        ImportCollection::Entries,
        written(5),
        Some("line 5"),
        false,
        &[],
    )
    .await;
    fx.batch(
        first_id,
        ImportCollection::Food,
        unchanged(2),
        Some("end"),
        true,
        &[],
    )
    .await;
    fx.seed_ledger().await; // the ledger is not empty any more: only the copy keeps `verbatim`
    first
        .finish(RunOutcome::Failed(FailureCause::Unreachable))
        .await
        .expect("finish");

    let second = fx.engine.start(ctx, resume_run()).await.expect("resume");
    assert_eq!(second.checkpoint(ImportCollection::Entries), Some("line 5"));
    assert_eq!(second.checkpoint(ImportCollection::Food), Some("end"));
    assert_eq!(second.checkpoint(ImportCollection::Treatments), None);
    let mode: String = fx.run_row(second.id()).await.get("stamp_mode");
    assert_eq!(mode, "verbatim");
    let rows: Vec<(String, Option<String>, bool, i64, i64, i64)> = sqlx::query_as(
        "SELECT collection, checkpoint, done, read, inserted, written FROM ns_import_collections
         WHERE run_id = ? ORDER BY collection",
    )
    .bind(second.id().get())
    .fetch_all(&fx.db.pool)
    .await
    .expect("copied");
    assert_eq!(
        rows,
        vec![
            (
                "entries".to_owned(),
                Some("line 5".to_owned()),
                false,
                0,
                0,
                0
            ),
            ("food".to_owned(), Some("end".to_owned()), true, 0, 0, 0),
        ]
    );
    drop(second);
    fx.db.close().await;
}

async fn assert_not_resumable(fx: &Fx, start: StartRun) {
    let err = fx
        .engine
        .start(token_ctx(), start)
        .await
        .expect_err("not resumable");
    assert!(matches!(err, ImportError::NotResumable), "{err:?}");
}

#[tokio::test]
async fn resume_without_any_run_is_not_resumable() {
    let fx = fx().await;
    assert_not_resumable(&fx, resume_run()).await;
    // The refused start left nothing behind.
    assert_eq!(fx.scalar("SELECT count(*) FROM ns_import_runs").await, 0);
    fx.db.close().await;
}

#[tokio::test]
async fn resume_of_a_complete_run_is_not_resumable() {
    let fx = fx().await;
    let run = fx
        .engine
        .start(token_ctx(), start_run())
        .await
        .expect("start");
    run.finish(RunOutcome::Complete).await.expect("finish");
    assert_not_resumable(&fx, resume_run()).await;
    fx.db.close().await;
}

#[tokio::test]
async fn resume_past_a_completed_run_is_not_resumable() {
    let fx = fx().await;
    let failed = fx
        .engine
        .start(token_ctx(), start_run())
        .await
        .expect("first");
    failed
        .finish(RunOutcome::Failed(FailureCause::Unreachable))
        .await
        .expect("finish");
    let complete = fx
        .engine
        .start(token_ctx(), start_run())
        .await
        .expect("second");
    complete.finish(RunOutcome::Complete).await.expect("finish");
    assert_not_resumable(&fx, resume_run()).await;
    fx.db.close().await;
}

async fn cancelled_run(fx: &Fx) {
    let run = fx
        .engine
        .start(token_ctx(), start_run())
        .await
        .expect("start");
    run.finish(RunOutcome::Cancelled).await.expect("finish");
}

#[tokio::test]
async fn resume_of_another_source_kind_is_not_resumable() {
    let fx = fx().await;
    cancelled_run(&fx).await;
    let start = StartRun {
        source: ImportSource::MongoExport,
        ..resume_run()
    };
    assert_not_resumable(&fx, start).await;
    fx.db.close().await;
}

#[tokio::test]
async fn resume_at_another_fidelity_is_not_resumable() {
    let fx = fx().await;
    cancelled_run(&fx).await;
    let start = StartRun {
        fidelity: Fidelity::Api,
        ..resume_run()
    };
    assert_not_resumable(&fx, start).await;
    fx.db.close().await;
}

#[tokio::test]
async fn resume_with_other_site_units_is_not_resumable() {
    let fx = fx().await;
    cancelled_run(&fx).await;
    let start = StartRun {
        site_units: GlucoseUnit::MgDl,
        ..resume_run()
    };
    assert_not_resumable(&fx, start).await;
    fx.db.close().await;
}

#[tokio::test]
async fn resume_of_another_source_key_is_not_resumable() {
    let fx = fx().await;
    cancelled_run(&fx).await;
    let mut key = KEY;
    key[31] ^= 1;
    let start = StartRun {
        source_key: key,
        ..resume_run()
    };
    assert_not_resumable(&fx, start).await;
    fx.db.close().await;
}

#[tokio::test]
async fn a_chain_of_two_resumes_keeps_done() {
    let fx = fx().await;
    let ctx = token_ctx();
    let first = fx.engine.start(ctx, start_run()).await.expect("first");
    fx.batch(
        first.id(),
        ImportCollection::Treatments,
        written(3),
        Some("t"),
        true,
        &[],
    )
    .await;
    first
        .finish(RunOutcome::Cancelled)
        .await
        .expect("first finish");
    let second = fx.engine.start(ctx, resume_run()).await.expect("second");
    fx.batch(
        second.id(),
        ImportCollection::Entries,
        written(1),
        Some("e"),
        false,
        &[],
    )
    .await;
    second
        .finish(RunOutcome::Failed(FailureCause::Unreachable))
        .await
        .expect("second finish");
    let third = fx.engine.start(ctx, resume_run()).await.expect("third");
    let rows: Vec<(String, Option<String>, bool)> = sqlx::query_as(
        "SELECT collection, checkpoint, done FROM ns_import_collections WHERE run_id = ? ORDER BY collection",
    )
    .bind(third.id().get())
    .fetch_all(&fx.db.pool)
    .await
    .expect("rows");
    assert_eq!(
        rows,
        vec![
            ("entries".to_owned(), Some("e".to_owned()), false),
            ("treatments".to_owned(), Some("t".to_owned()), true),
        ]
    );
    drop(third);
    fx.db.close().await;
}

// ---- recover ------------------------------------------------------------------------------------------------

#[tokio::test]
async fn recover_ends_a_running_row_without_a_live_run_as_interrupted() {
    let fx = fx().await;
    let run = fx
        .engine
        .start(token_ctx(), start_run())
        .await
        .expect("start");
    let id = run.id();
    drop(run);
    fx.clock.set(EpochMillis::new(T + 60_000));
    assert_eq!(fx.engine.recover().await.expect("recover"), Some(id));
    let row = fx.run_row(id).await;
    assert_eq!(row.get::<String, _>("state"), "failed");
    assert_eq!(
        row.get::<Option<String>, _>("failure").as_deref(),
        Some("interrupted")
    );
    assert_eq!(row.get::<Option<i64>, _>("ended_at"), Some(T + 60_000));
    // Nothing is left to recover.
    assert_eq!(fx.engine.recover().await.expect("again"), None);
    fx.db.close().await;
}

#[tokio::test]
async fn recover_leaves_a_live_run_alone() {
    let fx = fx().await;
    let run = fx
        .engine
        .start(token_ctx(), start_run())
        .await
        .expect("start");
    assert_eq!(fx.engine.recover().await.expect("recover"), None);
    assert_eq!(fx.state(run.id()).await, ("running".to_owned(), None));
    drop(run);
    fx.db.close().await;
}

#[tokio::test]
async fn a_dropped_run_is_recovered_by_the_next_start() {
    let fx = fx().await;
    let dropped = fx
        .engine
        .start(token_ctx(), start_run())
        .await
        .expect("first");
    let dropped_id = dropped.id();
    drop(dropped);
    let next = fx
        .engine
        .start(token_ctx(), start_run())
        .await
        .expect("next");
    assert_eq!(
        fx.state(dropped_id).await,
        ("failed".to_owned(), Some("interrupted".to_owned()))
    );
    assert_eq!(fx.state(next.id()).await, ("running".to_owned(), None));
    drop(next);
    fx.db.close().await;
}

#[tokio::test]
async fn a_recovered_run_without_an_entry_gets_one_with_its_actor_and_no_client_ip() {
    let fx = fx().await;
    let ctx = token_ctx();
    let run = fx.engine.start(ctx, start_run()).await.expect("start");
    let id = run.id();
    drop(run);
    // The next start comes from someone else; the entry still names the run's actor.
    let next = fx
        .engine
        .start(t1scout_core::audit::test_audit_context(), start_run())
        .await
        .expect("next");
    let token = ctx.actor.actor_id().expect("token").as_bytes().to_vec();
    assert_eq!(
        fx.import_audits().await,
        vec![(
            "token".to_owned(),
            Some(token),
            None,
            format!("run {} mongodb", id.get())
        )]
    );
    assert_eq!(fx.run_row(id).await.get::<i64, _>("audited"), 1);
    drop(next);
    fx.db.close().await;
}

#[tokio::test]
async fn a_recovered_run_that_has_its_entry_gets_no_second() {
    let fx = fx().await;
    let ctx = token_ctx();
    let run = fx.engine.start(ctx, start_run()).await.expect("start");
    fx.batch(
        run.id(),
        ImportCollection::Entries,
        written(2),
        Some("2"),
        false,
        &[],
    )
    .await;
    drop(run);
    fx.engine.recover().await.expect("recover");
    assert_eq!(fx.import_audits().await.len(), 1);
    fx.db.close().await;
}

#[tokio::test]
async fn a_batch_that_commits_after_the_run_was_dropped_is_seen_by_recover() {
    let fx = fx().await;
    let ctx = token_ctx();
    let run = fx.engine.start(ctx, quiet_run()).await.expect("start");
    let id = run.id();
    // The driver dropped the run while its last batch was still committing: the permit is free and the batch
    // lands afterwards, writing documents and the run's entry. This checks the outcome only; that `recover`
    // cannot decide on a stale pooled read is by construction: `run::Running` carries no `quiet` or `written`,
    // so the decision comes from the guard read inside recover's own transaction.
    drop(run);
    fx.batch(
        id,
        ImportCollection::Entries,
        written(1),
        Some("1"),
        false,
        &[],
    )
    .await;
    assert_eq!(fx.engine.recover().await.expect("recover"), Some(id));
    // The quiet run wrote, so its record stays, and the batch's entry is the only one.
    assert_eq!(
        fx.state(id).await,
        ("failed".to_owned(), Some("interrupted".to_owned()))
    );
    assert_eq!(fx.import_audits().await.len(), 1);
    fx.db.close().await;
}

#[tokio::test]
async fn a_stored_actor_without_a_rust_variant_stops_recover_and_start() {
    let fx = fx().await;
    sqlx::query(
        "INSERT INTO ns_import_runs (state, source_kind, source_key, fidelity, stamp_mode, site_units,
             version_tested, quiet, actor_kind, actor_id, started_at)
         VALUES ('running', 'api', zeroblob(32), 'api', 'fresh', 'mmol', 1, 0, 'user', zeroblob(16), 1)",
    )
    .execute(&fx.db.pool)
    .await
    .expect("user row");
    let recovered = fx.engine.recover().await.expect_err("recover");
    assert!(matches!(recovered, ImportError::Internal), "{recovered:?}");
    let started = fx
        .engine
        .start(token_ctx(), start_run())
        .await
        .expect_err("start");
    assert!(matches!(started, ImportError::Internal), "{started:?}");
    assert_eq!(
        fx.scalar("SELECT count(*) FROM ns_import_runs WHERE state = 'running'")
            .await,
        1
    );
    assert!(fx.import_audits().await.is_empty());
    fx.db.close().await;
}

// ---- finish -------------------------------------------------------------------------------------------------

#[tokio::test]
async fn finish_complete_sets_state_and_end_time() {
    let fx = fx().await;
    let ctx = token_ctx();
    let run = fx.engine.start(ctx, start_run()).await.expect("start");
    let id = run.id();
    fx.batch(id, ImportCollection::Entries, written(2), None, true, &[])
        .await;
    fx.clock.set(EpochMillis::new(T + 5_000));
    let report = run.finish(RunOutcome::Complete).await.expect("finish");
    assert_eq!((report.result, report.failure), (RunState::Complete, None));
    assert_eq!(report.ended_at, Some(T + 5_000));
    assert_eq!(fx.state(id).await, ("complete".to_owned(), None));
    fx.db.close().await;
}

#[tokio::test]
async fn finish_cancelled_sets_state_without_cause() {
    let fx = fx().await;
    let run = fx
        .engine
        .start(token_ctx(), start_run())
        .await
        .expect("start");
    let id = run.id();
    run.finish(RunOutcome::Cancelled).await.expect("finish");
    assert_eq!(fx.state(id).await, ("cancelled".to_owned(), None));
    fx.db.close().await;
}

#[tokio::test]
async fn finish_failed_stores_the_cause() {
    let fx = fx().await;
    let run = fx
        .engine
        .start(token_ctx(), start_run())
        .await
        .expect("start");
    let id = run.id();
    let report = run
        .finish(RunOutcome::Failed(FailureCause::WrongCredential))
        .await
        .expect("finish");
    assert_eq!(report.failure, Some(FailureCause::WrongCredential));
    assert_eq!(
        fx.state(id).await,
        ("failed".to_owned(), Some("wrong_credential".to_owned()))
    );
    fx.db.close().await;
}

#[tokio::test]
async fn finish_complete_with_a_collection_not_done_is_failed_internal() {
    let fx = fx().await;
    let ctx = token_ctx();
    let run = fx.engine.start(ctx, start_run()).await.expect("start");
    let id = run.id();
    fx.batch(id, ImportCollection::Entries, written(2), None, true, &[])
        .await;
    fx.batch(
        id,
        ImportCollection::Treatments,
        written(1),
        Some("p1"),
        false,
        &[],
    )
    .await;
    let report = run.finish(RunOutcome::Complete).await.expect("finish");
    assert_eq!(
        (report.result, report.failure),
        (RunState::Failed, Some(FailureCause::Internal))
    );
    assert_eq!(
        fx.state(id).await,
        ("failed".to_owned(), Some("internal".to_owned()))
    );
    fx.db.close().await;
}

#[tokio::test]
async fn finish_records_the_entry_of_a_run_that_wrote_nothing() {
    let fx = fx().await;
    let ctx = token_ctx();
    let run = fx.engine.start(ctx, start_run()).await.expect("start");
    let id = run.id();
    fx.batch(id, ImportCollection::Entries, unchanged(4), None, true, &[])
        .await;
    assert!(fx.import_audits().await.is_empty());
    run.finish(RunOutcome::Complete).await.expect("finish");
    let token = ctx.actor.actor_id().expect("token").as_bytes().to_vec();
    assert_eq!(
        fx.import_audits().await,
        vec![(
            "token".to_owned(),
            Some(token),
            Some(IP.to_string()),
            format!("run {} mongodb", id.get())
        )]
    );
    assert_eq!(fx.run_row(id).await.get::<i64, _>("audited"), 1);
    fx.db.close().await;
}

#[tokio::test]
async fn finish_does_not_record_a_second_entry_after_a_batch_recorded_it() {
    let fx = fx().await;
    let ctx = token_ctx();
    let run = fx.engine.start(ctx, start_run()).await.expect("start");
    let id = run.id();
    fx.batch(id, ImportCollection::Entries, written(3), None, false, &[])
        .await;
    fx.batch(id, ImportCollection::Entries, written(3), None, true, &[])
        .await;
    assert_eq!(fx.import_audits().await.len(), 1);
    run.finish(RunOutcome::Complete).await.expect("finish");
    assert_eq!(fx.import_audits().await.len(), 1);
    fx.db.close().await;
}

#[tokio::test]
async fn finish_after_the_record_ended_is_run_ended() {
    let fx = fx().await;
    let run = fx
        .engine
        .start(token_ctx(), start_run())
        .await
        .expect("start");
    sqlx::query("UPDATE ns_import_runs SET state = 'cancelled', ended_at = 1 WHERE id = ?")
        .bind(run.id().get())
        .execute(&fx.db.pool)
        .await
        .expect("end behind the engine");
    let err = run.finish(RunOutcome::Complete).await.expect_err("ended");
    assert!(matches!(err, ImportError::RunEnded));
    assert!(fx.import_audits().await.is_empty());
    fx.db.close().await;
}

async fn quiet_without_writes(fx: &Fx) -> (ImportRun, RunId) {
    let ctx = token_ctx();
    let run = fx.engine.start(ctx, quiet_run()).await.expect("start");
    let id = run.id();
    fx.batch(
        id,
        ImportCollection::Entries,
        BatchCounts {
            unchanged: 3,
            skipped: 1,
            ..BatchCounts::default()
        },
        Some("3"),
        true,
        &[skip(SkipReason::MissingId, 4)],
    )
    .await;
    (run, id)
}

async fn assert_no_record(fx: &Fx, id: RunId) {
    assert!(!fx.run_exists(id).await);
    assert_eq!(
        fx.scalar("SELECT count(*) FROM ns_import_collections")
            .await,
        0
    );
    assert_eq!(fx.scalar("SELECT count(*) FROM ns_import_skips").await, 0);
    assert!(fx.import_audits().await.is_empty());
}

#[tokio::test]
async fn a_quiet_run_without_writes_deletes_its_record_when_it_completes() {
    let fx = fx().await;
    let (run, id) = quiet_without_writes(&fx).await;
    let report = run.finish(RunOutcome::Complete).await.expect("finish");
    // The report is still returned, read before the delete.
    assert_eq!(report.result, RunState::Complete);
    assert_eq!(report.collections.len(), 1);
    assert_no_record(&fx, id).await;
    fx.db.close().await;
}

#[tokio::test]
async fn a_quiet_run_without_writes_deletes_its_record_when_it_fails() {
    let fx = fx().await;
    let (run, id) = quiet_without_writes(&fx).await;
    run.finish(RunOutcome::Failed(FailureCause::Unreachable))
        .await
        .expect("finish");
    assert_no_record(&fx, id).await;
    fx.db.close().await;
}

#[tokio::test]
async fn a_quiet_run_without_writes_deletes_its_record_when_it_is_cancelled() {
    let fx = fx().await;
    let (run, id) = quiet_without_writes(&fx).await;
    run.finish(RunOutcome::Cancelled).await.expect("finish");
    assert_no_record(&fx, id).await;
    fx.db.close().await;
}

#[tokio::test]
async fn a_quiet_run_without_writes_deletes_its_record_when_it_is_recovered() {
    let fx = fx().await;
    let (run, id) = quiet_without_writes(&fx).await;
    drop(run);
    assert_eq!(fx.engine.recover().await.expect("recover"), Some(id));
    assert_no_record(&fx, id).await;
    fx.db.close().await;
}

#[tokio::test]
async fn a_quiet_run_that_wrote_keeps_its_record() {
    let fx = fx().await;
    let ctx = token_ctx();
    let run = fx.engine.start(ctx, quiet_run()).await.expect("start");
    let id = run.id();
    fx.batch(
        id,
        ImportCollection::Treatments,
        written(1),
        None,
        true,
        &[],
    )
    .await;
    run.finish(RunOutcome::Complete).await.expect("finish");
    assert_eq!(fx.state(id).await, ("complete".to_owned(), None));
    assert_eq!(fx.import_audits().await.len(), 1);
    fx.db.close().await;
}

#[tokio::test]
async fn the_run_after_a_deleted_one_gets_a_larger_id() {
    let fx = fx().await;
    let (run, deleted) = quiet_without_writes(&fx).await;
    run.finish(RunOutcome::Complete).await.expect("finish");
    let next = fx
        .engine
        .start(token_ctx(), start_run())
        .await
        .expect("next");
    assert!(next.id().get() > deleted.get());
    drop(next);
    fx.db.close().await;
}

// ---- cancel -------------------------------------------------------------------------------------------------

#[tokio::test]
async fn cancel_reaches_the_live_run_only() {
    let fx = fx().await;
    let mut run = fx
        .engine
        .start(token_ctx(), start_run())
        .await
        .expect("start");
    assert!(!fx.engine.cancel(RunId(run.id().get() + 1)));
    assert!(fx.engine.cancel(run.id()));
    // Resolves at once: the switch is already set.
    run.cancelled().await;
    let id = run.id();
    drop(run);
    // No live run any more.
    assert!(!fx.engine.cancel(id));
    fx.db.close().await;
}

// ---- report -------------------------------------------------------------------------------------------------

async fn reported_run(fx: &Fx) -> RunId {
    let ctx = token_ctx();
    let run = fx.engine.start(ctx, start_run()).await.expect("start");
    let id = run.id();
    let field_note = NewSkip {
        kind: SkipKind::Field,
        field: Some("srvModified"),
        detail: Some("string"),
        ..skip(SkipReason::NotNumeric, 2)
    };
    let conflict = NewSkip {
        kind: SkipKind::Conflict,
        ..skip(SkipReason::ChangedInT1scout, 3)
    };
    fx.batch(
        id,
        ImportCollection::Entries,
        BatchCounts {
            inserted: 3,
            updated: 1,
            unchanged: 2,
            skipped: 2,
            conflicts: 1,
            soft_deleted: 1,
            written: 4,
        },
        Some("9"),
        false,
        &[
            skip(SkipReason::MissingId, 0),
            field_note,
            skip(SkipReason::MissingId, 5),
            conflict,
            skip(SkipReason::DuplicateId, 7),
        ],
    )
    .await;
    fx.batch(
        id,
        ImportCollection::Entries,
        written(2),
        Some("11"),
        true,
        &[],
    )
    .await;
    fx.batch(id, ImportCollection::Food, unchanged(1), None, true, &[])
        .await;
    run.finish(RunOutcome::Complete).await.expect("finish");
    id
}

#[tokio::test]
async fn report_reads_counters_and_skip_counts_back() {
    let fx = fx().await;
    let id = reported_run(&fx).await;
    let report = fx.engine.report(id).await.expect("report").expect("exists");
    assert_eq!(report.run, id);
    assert_eq!(report.source, "mongodb");
    assert_eq!(report.fidelity, Fidelity::Exact);
    assert_eq!(report.source_version.as_deref(), Some("15.0.9"));
    assert!(!report.version_not_tested);
    assert_eq!(report.actor.kind, "token");
    assert_eq!(report.started_at, T);
    assert_eq!(report.result, RunState::Complete);
    let entries = CollectionReport {
        collection: ImportCollection::Entries,
        done: true,
        read: 11,
        inserted: 5,
        updated: 1,
        unchanged: 2,
        skipped: 2,
        conflicts: 1,
        soft_deleted: 1,
        written: 6,
        skips: vec![
            SkipCount {
                kind: SkipKind::Conflict,
                reason: SkipReason::ChangedInT1scout,
                count: 1,
            },
            SkipCount {
                kind: SkipKind::Field,
                reason: SkipReason::NotNumeric,
                count: 1,
            },
            SkipCount {
                kind: SkipKind::Skip,
                reason: SkipReason::DuplicateId,
                count: 1,
            },
            SkipCount {
                kind: SkipKind::Skip,
                reason: SkipReason::MissingId,
                count: 2,
            },
        ],
    };
    let food = CollectionReport {
        collection: ImportCollection::Food,
        done: true,
        read: 1,
        inserted: 0,
        updated: 0,
        unchanged: 1,
        skipped: 0,
        conflicts: 0,
        soft_deleted: 0,
        written: 0,
        skips: Vec::new(),
    };
    assert_eq!(report.collections, vec![entries, food]);
    fx.db.close().await;
}

#[tokio::test]
async fn report_of_an_unknown_run_is_none() {
    let fx = fx().await;
    assert_eq!(fx.engine.report(RunId(42)).await.expect("report"), None);
    fx.db.close().await;
}

#[tokio::test]
async fn skips_page_by_seq() {
    let fx = fx().await;
    let id = reported_run(&fx).await;
    let first = fx.engine.skips(id, 0, 2).await.expect("page 1");
    assert_eq!(first.iter().map(|s| s.seq).collect::<Vec<_>>(), vec![1, 2]);
    assert_eq!(first[1].field.as_deref(), Some("srvModified"));
    assert_eq!(first[1].detail.as_deref(), Some("string"));
    assert_eq!(first[1].position, 2);
    let rest = fx.engine.skips(id, 2, 10).await.expect("page 2");
    assert_eq!(
        rest.iter().map(|s| s.seq).collect::<Vec<_>>(),
        vec![3, 4, 5]
    );
    assert_eq!(rest[2].reason, SkipReason::DuplicateId);
    assert!(fx.engine.skips(id, 5, 10).await.expect("end").is_empty());
    fx.db.close().await;
}

#[tokio::test]
async fn skips_cap_the_page_size() {
    let fx = fx().await;
    let ctx = token_ctx();
    let run = fx.engine.start(ctx, start_run()).await.expect("start");
    let id = run.id();
    let many: Vec<NewSkip> = (0..1_001).map(|n| skip(SkipReason::NotJson, n)).collect();
    fx.batch(
        id,
        ImportCollection::Entries,
        BatchCounts {
            skipped: 1_001,
            ..BatchCounts::default()
        },
        None,
        false,
        &many,
    )
    .await;
    let page = fx.engine.skips(id, 0, u16::MAX).await.expect("page");
    assert_eq!(page.len(), usize::from(MAX_SKIP_PAGE));
    assert_eq!(page.last().map(|s| s.seq), Some(1_000));
    drop(run);
    fx.db.close().await;
}

#[tokio::test]
async fn skip_rows_spanning_two_chunks_are_numbered_in_order() {
    let fx = fx().await;
    let ctx = token_ctx();
    let run = fx.engine.start(ctx, start_run()).await.expect("start");
    let id = run.id();
    let count = report::SKIP_ROWS_PER_CHUNK + 5;
    let many: Vec<NewSkip> = (0..count as u64)
        .map(|n| skip(SkipReason::NotJson, n))
        .collect();
    let counts = BatchCounts {
        skipped: u32::try_from(count).expect("count"),
        ..BatchCounts::default()
    };
    fx.batch(id, ImportCollection::Entries, counts, None, false, &many)
        .await;
    fx.batch(
        id,
        ImportCollection::Entries,
        counts,
        None,
        false,
        &many[..1],
    )
    .await;
    let (rows, max, mismatched): (i64, i64, i64) = sqlx::query_as(
        "SELECT count(*), max(seq), sum(seq <> position + 1 AND seq <= ?2) FROM ns_import_skips WHERE run_id = ?1",
    )
    .bind(id.get())
    .bind(i64::try_from(count).expect("count"))
    .fetch_one(&fx.db.pool)
    .await
    .expect("numbers");
    let count = i64::try_from(count).expect("count");
    assert_eq!((rows, max, mismatched), (count + 1, count + 1, 0));
    drop(run);
    fx.db.close().await;
}

#[tokio::test]
async fn report_json_has_only_the_documented_keys() {
    let fx = fx().await;
    let id = reported_run(&fx).await;
    let report = fx.engine.report(id).await.expect("report").expect("exists");
    let json = serde_json::to_value(&report).expect("json");
    let keys = |value: &serde_json::Value| {
        let mut keys: Vec<String> = value.as_object().expect("object").keys().cloned().collect();
        keys.sort();
        keys
    };
    assert_eq!(
        keys(&json),
        [
            "actor",
            "collections",
            "endedAt",
            "failure",
            "fidelity",
            "result",
            "run",
            "source",
            "sourceVersion",
            "startedAt",
            "versionNotTested"
        ]
    );
    assert_eq!(keys(&json["actor"]), ["id", "kind"]);
    assert_eq!(
        keys(&json["collections"][0]),
        [
            "collection",
            "conflicts",
            "done",
            "inserted",
            "read",
            "skipped",
            "skips",
            "softDeleted",
            "unchanged",
            "updated",
            "written"
        ]
    );
    assert_eq!(
        keys(&json["collections"][0]["skips"][0]),
        ["count", "kind", "reason"]
    );
    assert_eq!(json["source"], "mongodb");
    assert_eq!(json["result"], "complete");
    assert_eq!(json["collections"][0]["collection"], "entries");
    // Nothing the report must not show, anywhere in it: the source key, checkpoints, quiet and stamp modes.
    let text = json.to_string();
    for absent in [
        "sourceKey",
        "source_key",
        "checkpoint",
        "quiet",
        "stamp",
        "verbatim",
        "line 5",
        "\"11\"",
    ] {
        assert!(!text.contains(absent), "{absent} in {text}");
    }
    let key_bytes: Vec<serde_json::Value> = KEY.iter().map(|b| (*b).into()).collect();
    assert!(!text.contains(&serde_json::Value::from(key_bytes).to_string()));
    let skip_json =
        serde_json::to_value(fx.engine.skips(id, 0, 1).await.expect("skips")).expect("json");
    assert_eq!(
        keys(&skip_json[0]),
        [
            "collection",
            "detail",
            "field",
            "kind",
            "nsId",
            "position",
            "reason",
            "seq"
        ]
    );
    fx.db.close().await;
}

#[tokio::test]
async fn resume_after_a_crash_continues_the_interrupted_run() {
    let fx = fx().await;
    let run = fx
        .engine
        .start(token_ctx(), start_run())
        .await
        .expect("start");
    let crashed = run.id();
    fx.batch(
        crashed,
        ImportCollection::Entries,
        written(2),
        Some("line 2"),
        false,
        &[],
    )
    .await;
    drop(run);
    let resumed = fx
        .engine
        .start(token_ctx(), resume_run())
        .await
        .expect("resume");
    assert_eq!(
        fx.state(crashed).await,
        ("failed".to_owned(), Some("interrupted".to_owned()))
    );
    assert_eq!(
        resumed.checkpoint(ImportCollection::Entries),
        Some("line 2")
    );
    // `Debug` of the live run names it by id only, never its checkpoints.
    let debug = format!("{resumed:?}");
    assert!(!debug.contains("line 2"), "{debug}");
    drop(resumed);
    fx.db.close().await;
}

#[tokio::test]
async fn end_refuses_a_state_and_cause_the_checks_refuse_before_sql() {
    let fx = fx().await;
    let run = fx
        .engine
        .start(token_ctx(), start_run())
        .await
        .expect("start");
    let now = fx.clock.now();
    let mut conn = fx.db.pool.acquire().await.expect("conn");
    for (state, failure) in [
        (RunState::Failed, None),
        (RunState::Complete, Some(FailureCause::Internal)),
        (RunState::Cancelled, Some(FailureCause::Unreachable)),
        (RunState::Running, None),
    ] {
        let err = run::end(&mut conn, run.id(), state, failure, now)
            .await
            .expect_err("refused");
        assert!(
            matches!(err, ImportError::Internal),
            "{state:?} {failure:?}"
        );
    }
    drop(conn);
    assert_eq!(fx.state(run.id()).await, ("running".to_owned(), None));
    drop(run);
    fx.db.close().await;
}
