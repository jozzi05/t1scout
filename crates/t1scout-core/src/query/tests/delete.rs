//! Bounded `delete_where`: cascade, validation, chunks, timeout rollback and plans.

use std::time::Duration;

use sqlx::SqliteConnection;

use super::columns::{FixtureColumn, FixtureExtColumn};
use super::fixture::{
    ExtField, FixtureExt, T, ext_col, ext_core_col, insert_many, insert_many_device, instant,
    open_empty, open_fixture,
};
use crate::change_feed::ChangeFeed;
use crate::db::WriteTx;
use crate::id::CoreId;
use crate::query::sql::explain_delete_where;
use crate::query::{
    CmpOp, DEFAULT_STATEMENT_BUDGET, Filter, InvalidQuery, MAX_DELETE_ROWS, Pattern, QueryError,
    RegexBudget, Value, Visibility, count, delete_where,
};

const PLAN_ROWS: usize = 1_500;
const BOUNDED_SLOW_SQL: &str = "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c WHERE x < 100000) SELECT count(*) FROM c";

async fn raw_slow(conn: &mut SqliteConnection) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(BOUNDED_SLOW_SQL)
        .fetch_one(&mut *conn)
        .await
}

async fn count_table(conn: &mut SqliteConnection, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&mut *conn)
        .await
        .expect("count")
}

fn slow_regex() -> Filter<ExtField> {
    let mut budget = RegexBudget::new();
    Filter::Regex {
        col: ext_core_col(FixtureColumn::Device),
        pattern: Pattern::new("b+a", false, &mut budget).expect("pattern"),
    }
}

#[tokio::test]
async fn d1_delete_all_returns_sorted_ids_including_soft_deleted() {
    let fx = open_fixture().await;
    let mut tx = WriteTx::begin_for_tests(&fx.db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let ids =
        delete_where::<FixtureExt>(&mut tx, &Filter::And(vec![]), 100, DEFAULT_STATEMENT_BUDGET)
            .await
            .expect("delete");
    let mut sorted = ids.clone();
    sorted.sort();
    assert_eq!(ids, sorted);
    assert_eq!(ids.len(), 7);
    assert!(ids.contains(&fx.id(7)));
    assert_eq!(
        count_table(&mut tx, "SELECT count(*) FROM fixture_items").await,
        0
    );
    assert_eq!(
        count_table(&mut tx, "SELECT count(*) FROM fixture_ext").await,
        0
    );
    assert_eq!(
        count_table(&mut tx, "SELECT count(*) FROM fixture_parts").await,
        0
    );
    tx.commit().await.expect("commit");
    fx.db.close().await;
}

#[tokio::test]
async fn d2_invalid_filter_deletes_nothing_and_runs_no_sql() {
    let db = open_empty().await;
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let err = delete_where::<FixtureExt>(
        &mut tx,
        &Filter::Regex {
            col: ext_core_col(FixtureColumn::Glucose),
            pattern: {
                let mut budget = RegexBudget::new();
                Pattern::new("a", false, &mut budget).expect("pattern")
            },
        },
        10,
        DEFAULT_STATEMENT_BUDGET,
    )
    .await
    .expect_err("regex on glucose");
    assert!(matches!(err, QueryError::Invalid(InvalidQuery::Operator)));
    let tables: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'fixture_items'",
    )
    .fetch_one(&mut *tx)
    .await
    .expect("sqlite_master");
    assert_eq!(tables, 0);
    tx.rollback().await.expect("rollback");
    db.close().await;

    let fx = open_fixture().await;
    let mut tx = WriteTx::begin_for_tests(&fx.db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let flood = Filter::Or((0..129).map(|_| Filter::And(vec![])).collect());
    let err = delete_where::<FixtureExt>(&mut tx, &flood, 10, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect_err("node flood");
    assert!(matches!(
        err,
        QueryError::Invalid(InvalidQuery::TooManyNodes)
    ));
    tx.rollback().await.expect("rollback");
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    let n = count::<FixtureExt>(
        &mut conn,
        &Filter::And(vec![]),
        Visibility::All,
        DEFAULT_STATEMENT_BUDGET,
    )
    .await
    .expect("count");
    assert_eq!(n, 7);
    drop(conn);
    fx.db.close().await;
}

#[tokio::test]
async fn d3_ext_filter_deletes_only_matching_core_rows() {
    let fx = open_fixture().await;
    let mut tx = WriteTx::begin_for_tests(&fx.db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let ids = delete_where::<FixtureExt>(
        &mut tx,
        &Filter::Cmp {
            col: ext_col(FixtureExtColumn::ClientId),
            op: CmpOp::Eq,
            value: Value::Text("c1".into()),
        },
        100,
        DEFAULT_STATEMENT_BUDGET,
    )
    .await
    .expect("delete");
    assert_eq!(ids, vec![fx.id(1)]);
    let remaining: Vec<Vec<u8>> = sqlx::query_scalar("SELECT id FROM fixture_items ORDER BY id")
        .fetch_all(&mut *tx)
        .await
        .expect("remaining");
    let remaining: Vec<CoreId> = remaining
        .into_iter()
        .map(|bytes| {
            let array: [u8; 16] = bytes.try_into().expect("16 bytes");
            CoreId::from_bytes(array)
        })
        .collect();
    assert_eq!(remaining.len(), 6);
    assert!(remaining.contains(&fx.id(6)));
    assert!(remaining.contains(&fx.id(7)));
    assert!(!remaining.contains(&fx.id(1)));
    tx.commit().await.expect("commit");
    fx.db.close().await;
}

#[tokio::test]
async fn d4_timeout_rolls_back_whole_transaction() {
    let fx = open_fixture().await;
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    insert_many_device(&mut conn, 20_000, "bulk").await;
    drop(conn);

    let before = {
        let mut conn = fx.db.pool.acquire().await.expect("acquire");
        let n = count_table(&mut conn, "SELECT count(*) FROM fixture_items").await;
        drop(conn);
        n
    };

    let mut tx = WriteTx::begin_for_tests(&fx.db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let marker = CoreId::from_bytes([0xff; 16]);
    sqlx::query(
        "INSERT INTO fixture_items (id, modified_at, deleted_at, measured_at, kind, glucose, trend, device, is_cal)
         VALUES (?1, ?2, NULL, ?2, 'sgv', 1.0, 0, 'marker', 0)",
    )
    .bind(marker.as_bytes().as_slice())
    .bind(T + 50_000)
    .execute(&mut *tx)
    .await
    .expect("marker");

    let err = delete_where::<FixtureExt>(
        &mut tx,
        &Filter::And(vec![]),
        MAX_DELETE_ROWS,
        Duration::ZERO,
    )
    .await
    .expect_err("timeout");
    assert!(matches!(err, QueryError::Timeout), "{err:?}");
    tx.rollback().await.expect("rollback");

    let mut tx = WriteTx::begin_for_tests(&fx.db.pool, ChangeFeed::new())
        .await
        .expect("begin after interrupt");
    assert_eq!(
        count_table(&mut tx, "SELECT count(*) FROM fixture_items").await,
        before
    );
    let marker_left: i64 =
        sqlx::query_scalar("SELECT count(*) FROM fixture_items WHERE device = 'marker'")
            .fetch_one(&mut *tx)
            .await
            .expect("marker count");
    assert_eq!(marker_left, 0);
    tx.rollback().await.expect("rollback second");
    fx.db.close().await;
}

#[tokio::test]
async fn d5_chunks_of_three_and_invalid_max_rows() {
    let fx = open_fixture().await;
    let mut all = Vec::new();
    let mut lengths = Vec::new();
    loop {
        let mut tx = WriteTx::begin_for_tests(&fx.db.pool, ChangeFeed::new())
            .await
            .expect("begin");
        let ids =
            delete_where::<FixtureExt>(&mut tx, &Filter::And(vec![]), 3, DEFAULT_STATEMENT_BUDGET)
                .await
                .expect("chunk");
        lengths.push(ids.len());
        all.extend(ids.iter().copied());
        tx.commit().await.expect("commit");
        if ids.len() < 3 {
            break;
        }
    }
    assert_eq!(lengths, vec![3, 3, 1]);
    let mut expected: Vec<CoreId> = (1..=7).map(|row| fx.id(row)).collect();
    expected.sort();
    all.sort();
    assert_eq!(all, expected);

    let fx = open_fixture().await;
    let mut tx = WriteTx::begin_for_tests(&fx.db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    for max_rows in [0, MAX_DELETE_ROWS + 1] {
        let err = delete_where::<FixtureExt>(
            &mut tx,
            &Filter::And(vec![]),
            max_rows,
            DEFAULT_STATEMENT_BUDGET,
        )
        .await
        .expect_err("delete rows");
        assert!(matches!(err, QueryError::Invalid(InvalidQuery::DeleteRows)));
    }
    assert_eq!(
        count_table(&mut tx, "SELECT count(*) FROM fixture_items").await,
        7
    );
    tx.rollback().await.expect("rollback");
    fx.db.close().await;
}

async fn delete_plan(analyze: bool) -> String {
    let fx = open_fixture().await;
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    insert_many(&mut conn, PLAN_ROWS).await;
    if analyze {
        sqlx::query("ANALYZE")
            .execute(&mut *conn)
            .await
            .expect("ANALYZE");
    }
    let plan = explain_delete_where::<FixtureExt>(
        &mut conn,
        &Filter::Cmp {
            col: ext_core_col(FixtureColumn::MeasuredAt),
            op: CmpOp::Lte,
            value: Value::Instant(instant(T + 10)),
        },
        100,
    )
    .await;
    drop(conn);
    fx.db.close().await;
    plan
}

fn assert_d6_plan(plan: &str) {
    assert!(plan.contains("fixture_items_measured_at"), "{plan}");
    assert!(!plan.contains("SCAN i"), "{plan}");
    for line in plan.lines() {
        assert!(!line.starts_with("SCAN fixture_items"), "{plan}");
    }
    assert!(
        plan.contains(
            "SEARCH fixture_items USING COVERING INDEX sqlite_autoindex_fixture_items_1 (id=?)"
        ) || plan
            .contains("SEARCH fixture_items USING INDEX sqlite_autoindex_fixture_items_1 (id=?)"),
        "{plan}"
    );
}

#[tokio::test]
async fn d6_delete_where_uses_measured_at_index() {
    let plan = delete_plan(false).await;
    assert_d6_plan(&plan);
}

#[tokio::test]
async fn d6_delete_where_uses_measured_at_index_after_analyze() {
    let plan = delete_plan(true).await;
    assert_d6_plan(&plan);
}

#[tokio::test]
async fn t2_delete_where_zero_budget_times_out_and_handler_is_removed() {
    let fx = open_fixture().await;
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    insert_many(&mut conn, 2_000).await;
    drop(conn);

    let before = {
        let mut conn = fx.db.pool.acquire().await.expect("acquire");
        let n = count_table(&mut conn, "SELECT count(*) FROM fixture_items").await;
        drop(conn);
        n
    };

    let mut tx = WriteTx::begin_for_tests(&fx.db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let err = delete_where::<FixtureExt>(&mut tx, &slow_regex(), MAX_DELETE_ROWS, Duration::ZERO)
        .await
        .expect_err("timeout");
    assert!(matches!(err, QueryError::Timeout), "{err:?}");
    raw_slow(&mut tx)
        .await
        .expect("handler removed after timeout");
    tx.rollback().await.expect("rollback");

    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    assert_eq!(
        count_table(&mut conn, "SELECT count(*) FROM fixture_items").await,
        before
    );
    drop(conn);
    fx.db.close().await;
}
