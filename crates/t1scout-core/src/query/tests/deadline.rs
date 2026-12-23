//! Statement deadline, handler cleanup, and cancellation.

use std::time::Duration;

use sqlx::SqliteConnection;
use tempfile::TempDir;

use super::columns::FixtureColumn;
use super::fixture::{FixtureTable, default_core_query, insert_many, install_schema, open_fixture};
use crate::db;
use crate::query::sql::{finish_deadline, install_deadline};
use crate::query::{DEFAULT_STATEMENT_BUDGET, Filter, NoExt, QueryError, search};

/// Enough fixture rows that a zero-budget search exceeds the 1 000-opcode progress step.
const FLOOD_ROWS: usize = 2_000;

/// Never finishes unless the progress-handler deadline interrupts it.
const UNBOUNDED_SQL: &str =
    "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n) SELECT count(*) FROM n";

/// Bounded, data-free statement with well over 1 000 VM opcodes.
const BOUNDED_SLOW_SQL: &str = "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c WHERE x < 100000) SELECT count(*) FROM c";

fn slow_query() -> crate::query::Query<super::fixture::CoreField> {
    default_core_query(Filter::Regex {
        col: FixtureColumn::Device,
        pattern: {
            let mut budget = crate::query::RegexBudget::new();
            crate::query::Pattern::new("b+a", false, &mut budget).expect("pattern")
        },
    })
}

async fn raw_slow(conn: &mut SqliteConnection) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(BOUNDED_SLOW_SQL)
        .fetch_one(&mut *conn)
        .await
}

async fn unbounded(conn: &mut SqliteConnection) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(UNBOUNDED_SQL)
        .fetch_one(&mut *conn)
        .await
}

async fn flood_fixture() -> super::fixture::Fixture {
    let fx = open_fixture().await;
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    insert_many(&mut conn, FLOOD_ROWS).await;
    drop(conn);
    fx
}

#[tokio::test]
async fn t1_zero_budget_times_out_and_handler_is_removed() {
    let fx = flood_fixture().await;
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    let q = slow_query();
    let err = search::<NoExt<FixtureTable>>(&mut conn, &q, Duration::ZERO)
        .await
        .expect_err("timeout");
    assert!(matches!(err, QueryError::Timeout), "{err:?}");

    raw_slow(&mut conn)
        .await
        .expect("handler removed after timeout");

    sqlx::query("DROP TABLE fixture_parts")
        .execute(&mut *conn)
        .await
        .expect("drop parts");
    sqlx::query("DROP TABLE fixture_ext")
        .execute(&mut *conn)
        .await
        .expect("drop ext");
    sqlx::query("DROP TABLE fixture_items")
        .execute(&mut *conn)
        .await
        .expect("drop items");
    let err = search::<NoExt<FixtureTable>>(&mut conn, &q, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect_err("missing table");
    assert!(matches!(err, QueryError::Db(_)), "{err:?}");

    install_schema(&mut conn).await;
    raw_slow(&mut conn)
        .await
        .expect("handler removed after db error");
    drop(conn);
    fx.db.close().await;
}

#[tokio::test]
async fn duration_max_budget_returns_fixture_rows() {
    let fx = open_fixture().await;
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    let q = default_core_query(Filter::And(vec![]));
    let rows = search::<NoExt<FixtureTable>>(&mut conn, &q, Duration::MAX)
        .await
        .expect("overflowing budget installs no handler");
    assert_eq!(rows.len(), 6);
    drop(conn);
    fx.db.close().await;
}

async fn pool_one() -> (TempDir, sqlx::SqlitePool) {
    let dir = TempDir::new().expect("temp dir");
    let path = dir.path().join("deadline.sqlite");
    let pool = db::sqlite_pool_options()
        .max_connections(1)
        .connect_with(db::sqlite_connect_options(&path))
        .await
        .expect("pool");
    (dir, pool)
}

async fn abandon_unbounded(pool: &sqlx::SqlitePool, budget: Duration) {
    let mut conn = pool.acquire().await.expect("acquire");
    install_schema(&mut conn).await;
    let start = install_deadline(&mut conn, budget)
        .await
        .expect("install deadline");
    let timed = tokio::time::timeout(Duration::from_millis(10), unbounded(&mut conn)).await;
    match timed {
        Err(_) => {}
        Ok(result) => {
            let finished = finish_deadline(&mut conn, result, "fixture_items", 0, start).await;
            panic!("unbounded statement finished before the future was dropped: {finished:?}");
        }
    }
    drop(conn);
}

async fn reacquire(pool: &sqlx::SqlitePool) -> sqlx::pool::PoolConnection<sqlx::Sqlite> {
    tokio::time::timeout(Duration::from_secs(5), pool.acquire())
        .await
        .expect("re-acquire within 5 s")
        .expect("acquire")
}

#[tokio::test]
async fn t1b_cancelled_search_clears_handler_on_release() {
    let (_dir, pool) = pool_one().await;
    abandon_unbounded(&pool, Duration::from_millis(300)).await;

    let mut conn = reacquire(&pool).await;
    raw_slow(&mut conn)
        .await
        .expect("after_release removed the expired handler");
    drop(conn);
    pool.close().await;
}

#[tokio::test]
async fn t1c_abandoned_statement_is_interrupted() {
    let (_dir, pool) = pool_one().await;
    abandon_unbounded(&pool, Duration::from_millis(300)).await;

    let mut conn = reacquire(&pool).await;
    raw_slow(&mut conn).await.expect("raw after interrupt");
    drop(conn);
    pool.close().await;
}
