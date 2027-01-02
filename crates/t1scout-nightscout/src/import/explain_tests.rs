//! EXPLAIN of every statement on the import tables, as production runs it (the same `const` text or builder), on
//! populated tables, before and after `ANALYZE`. Point and range lookups are primary-key `SEARCH`es; the three
//! exceptions are asserted and explained where they are checked.

use sqlx::{QueryBuilder, Row, Sqlite, SqlitePool};
use t1scout_core::test_db::{self, TestDb};
use t1scout_core::text::BoundedText;

use super::report::{self, NewSkip, SKIP_ROWS_PER_CHUNK, SkipKind, SkipReason};
use super::run;
use super::{ImportCollection, RunId};

/// Ended runs; every one has two collection rows and `SKIPS_PER_RUN` skip rows. The ledger has `RUNS` rows.
const RUNS: i64 = 2_000;
const SKIPS_PER_RUN: i64 = 20;

async fn seeded() -> TestDb {
    let db = test_db::open().await;
    for sql in [
        "WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < ?1)
         INSERT INTO ns_import_runs (state, source_kind, source_key, fidelity, stamp_mode, site_units,
             version_tested, quiet, actor_kind, started_at, ended_at)
         SELECT 'complete', 'api', zeroblob(32), 'api', 'fresh', 'mmol', 1, 0, 'system', n, n + 1 FROM seq",
        "WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < ?1)
         INSERT INTO ns_import_collections (run_id, collection, done, read, inserted, written)
         SELECT n, c.value, 1, 5, 5, 5 FROM seq, json_each('[\"entries\",\"food\"]') c",
        "WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < ?1 * ?2)
         INSERT INTO ns_import_skips (run_id, seq, collection, kind, reason, position)
         SELECT (n - 1) / ?2 + 1, (n - 1) % ?2 + 1, 'entries', 'skip', 'missing_id', n FROM seq",
        "WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < ?1)
         INSERT INTO ns_import_documents (collection, id_key, ns_id, id_kind, core_id, fingerprint, written_run)
         SELECT 'entries', printf('%024x', n), printf('%024x', n), 0, zeroblob(16), zeroblob(32), 1 FROM seq",
    ] {
        sqlx::query(sql)
            .bind(RUNS)
            .bind(SKIPS_PER_RUN)
            .execute(&db.pool)
            .await
            .expect("seed");
    }
    db
}

/// Plans `sql` with its `?1`…`?N` (or, for builder text, every plain `?`) bound to NULL.
async fn plan(pool: &SqlitePool, sql: &str) -> String {
    let numbered = (1..=12).filter(|n| sql.contains(&format!("?{n}"))).max();
    let binds = numbered.unwrap_or_else(|| sql.matches('?').count());
    let mut query = sqlx::query(sqlx::AssertSqlSafe(format!("EXPLAIN QUERY PLAN {sql}")));
    for _ in 0..binds {
        query = query.bind(Option::<i64>::None);
    }
    let rows = query.fetch_all(pool).await.expect("EXPLAIN");
    rows.iter()
        .map(|row| row.get::<String, _>("detail"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Plans the text a production builder produces.
async fn plan_builder(pool: &SqlitePool, builder: QueryBuilder<Sqlite>) -> String {
    plan(pool, builder.sql().as_str()).await
}

fn assert_starts(plan: &str, prefixes: &[&str]) {
    for prefix in prefixes {
        assert!(
            plan.lines().any(|line| line.starts_with(prefix)),
            "expected `{prefix}` in\n{plan}"
        );
    }
}

fn assert_no_scan(plan: &str) {
    assert!(
        plan.lines()
            .all(|line| !line.starts_with("SCAN") || line == "SCAN CONSTANT ROW"),
        "{plan}"
    );
}

async fn analyze(pool: &SqlitePool) {
    sqlx::query("ANALYZE").execute(pool).await.expect("ANALYZE");
}

fn skip_rows(n: usize) -> Vec<NewSkip> {
    (0..n)
        .map(|i| NewSkip {
            collection: ImportCollection::Entries,
            kind: SkipKind::Skip,
            reason: SkipReason::MissingId,
            ns_id: Some(BoundedText::new(format!("{i:024x}")).expect("id")),
            position: i as u64,
            field: None,
            detail: None,
        })
        .collect()
}

async fn check_all(pool: &SqlitePool) {
    const RUN_PK: &str = "SEARCH r USING INTEGER PRIMARY KEY (rowid=?)";
    const RUNS_PK: &str = "SEARCH ns_import_runs USING INTEGER PRIMARY KEY (rowid=?)";
    const COLLECTIONS_PK: &str = "SEARCH ns_import_collections USING PRIMARY KEY (run_id=?";
    const SKIPS_PK: &str = "SEARCH ns_import_skips USING PRIMARY KEY (run_id=?";

    let guard = plan(pool, run::GUARD_SQL).await;
    assert_starts(&guard, &[RUN_PK]);
    assert!(
        guard.contains("SEARCH c USING PRIMARY KEY (run_id=?)"),
        "{guard}"
    );
    assert_no_scan(&guard);

    for sql in [
        run::MARK_AUDITED_SQL,
        run::END_SQL,
        run::DELETE_SQL,
        report::RUN_SQL,
    ] {
        let plan = plan(pool, sql).await;
        assert_starts(&plan, &[RUNS_PK]);
        assert_no_scan(&plan);
    }

    // The running row: the partial unique index, not a scan of all runs.
    let running = plan(pool, run::RUNNING_SQL).await;
    assert_starts(
        &running,
        &["SEARCH ns_import_runs USING INDEX ns_import_runs_running (state=?)"],
    );
    assert_no_scan(&running);

    // The newest run: max(id) of an INTEGER PRIMARY KEY is read from the end of the b-tree, then a rowid lookup.
    let newest = plan(pool, run::NEWEST_SQL).await;
    assert_starts(&newest, &[RUNS_PK]);
    assert!(
        newest.lines().any(|l| l == "SEARCH ns_import_runs"),
        "{newest}"
    );
    assert_no_scan(&newest);

    // "Ledger empty": EXISTS stops at the first row, so this scan reads one row whatever the ledger's size.
    let ledger = plan(pool, run::LEDGER_EMPTY_SQL).await;
    assert!(
        ledger
            .lines()
            .any(|l| l.contains("SCAN ns_import_documents")),
        "{ledger}"
    );

    for sql in [
        run::UNFINISHED_SQL,
        run::COPY_SQL,
        report::COLLECTIONS_SQL,
        report::MAX_SEQ_SQL,
    ] {
        let plan = plan(pool, sql).await;
        assert_starts(
            &plan,
            &[if sql.contains("ns_import_skips") {
                SKIPS_PK
            } else {
                COLLECTIONS_PK
            }],
        );
        assert_no_scan(&plan);
        assert!(!plan.contains("TEMP B-TREE"), "{plan}");
    }
    assert_starts(
        &plan(pool, report::MAX_SEQ_SQL).await,
        &["SEARCH ns_import_skips USING PRIMARY KEY (run_id=?)"],
    );

    // Keyset page: a range of the primary key in its order.
    let skips = plan(pool, report::SKIPS_SQL).await;
    assert_starts(
        &skips,
        &["SEARCH ns_import_skips USING PRIMARY KEY (run_id=? AND seq>?)"],
    );
    assert_no_scan(&skips);
    assert!(!skips.contains("TEMP B-TREE"), "{skips}");

    // Skip counts: one run's primary-key range; the GROUP BY sorts only that run's rows (read for a report).
    let counts = plan(pool, report::SKIP_COUNTS_SQL).await;
    assert_starts(
        &counts,
        &["SEARCH ns_import_skips USING PRIMARY KEY (run_id=?)"],
    );
    assert!(
        counts.contains("USE TEMP B-TREE FOR GROUP BY"),
        "the accepted plan changed:\n{counts}"
    );
    assert_no_scan(&counts);

    // The upsert's conflict target is the primary key.
    let upsert = plan(pool, run::ADD_COUNTS_SQL).await;
    assert_no_scan(&upsert);
    let insert = plan(pool, run::INSERT_SQL).await;
    assert_no_scan(&insert);

    // The batched skip INSERT, full and partial chunk.
    for n in [SKIP_ROWS_PER_CHUNK, 3] {
        let rows = skip_rows(n);
        let plan = plan_builder(pool, report::insert_skips_query(RunId(RUNS + 1), 1, &rows)).await;
        assert!(
            plan.lines().all(|l| !l.starts_with("SCAN ns_import")),
            "{plan}"
        );
    }
}

#[tokio::test]
async fn every_statement_on_the_import_tables_uses_its_key() {
    let db = seeded().await;
    check_all(&db.pool).await;
    analyze(&db.pool).await;
    check_all(&db.pool).await;
    db.close().await;
}
