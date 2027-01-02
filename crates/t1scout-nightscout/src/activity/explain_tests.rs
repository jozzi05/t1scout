//! EXPLAIN of the production activity read statement (engine `search_page` over [`NsActivityExt`]) for directly
//! built queries: the Reporter day window (R9), the default 4-day window, `type` and `isValid` on a window, `_id`,
//! and an ascending window. First page and the keyset page at its real cursor, before and after `ANALYZE`.

use std::sync::Arc;

use sqlx::SqlitePool;
use t1scout_core::activity::ActivityColumn;
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::id::IdSource;
use t1scout_core::query::test_support::explain_search_page;
use t1scout_core::query::{
    CmpOp, Cursor, DEFAULT_STATEMENT_BUDGET, Dir, Field, Filter, PageQuery, SortKey, Value,
    Visibility,
};
use t1scout_core::test_db::{self, TestDb};
use t1scout_core::time::EpochMillis;

use super::ActivityStore;
use super::query::{NsActivityColumn, NsActivityExt, NsActivityField, V1_DEFAULT_SORT};
use crate::ids::NsIdSource;

const T: i64 = 1_768_464_000_000;
/// 20 000 activities, one a minute (about 14 days): every 10th `steps-total`, every 50th soft-deleted.
const ROWS: i64 = 20_000;
const STEP_MS: i64 = 60_000;
const END: i64 = T + (ROWS - 1) * STEP_MS;
const DAY_MS: i64 = 86_400_000;
const FOUR_DAYS_MS: i64 = 4 * DAY_MS;
/// The production page size.
const PAGE: u32 = 1_000;
/// For filters whose window holds fewer than two production pages.
const SMALL_PAGE: u32 = 100;
/// The ns id of row `n` is `printf('%024x', n)`.
const HEX_ID: &str = "000000000000000000000bb8";

/// Page 2 adds the keyset range, so the search is `(occurred_at>? AND occurred_at<?)` there.
const OCCURRED_AT_RANGE: &str = "SEARCH a USING INDEX activity_occurred_at_id (occurred_at>?";
const NS_BY_PK: &str = "SEARCH n USING INDEX sqlite_autoindex_ns_activity_1 (activity_id=?)";
const NS_BY_ID: &str = "SEARCH n USING INDEX ns_activity_ns_id (ns_id_match=?)";

async fn seeded() -> TestDb {
    let db = test_db::open().await;
    sqlx::query(
        "WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < ?1)
         INSERT INTO activity (id, modified_at, server_created_at, deleted_at, occurred_at, kind, bpm, steps)
         SELECT unhex(printf('%032x', n)), ?2, ?2, CASE WHEN n % 50 = 0 THEN ?2 END, ?2 + (n - 1) * ?3,
                CASE WHEN n % 10 = 0 THEN 'steps-total' ELSE 'hr-bpm' END,
                CASE WHEN n % 10 = 0 THEN NULL ELSE 70.0 END,
                CASE WHEN n % 10 = 0 THEN 1000.0 END
         FROM seq",
    )
    .bind(ROWS)
    .bind(T)
    .bind(STEP_MS)
    .execute(&db.pool)
    .await
    .expect("seed activity");
    sqlx::query(
        "WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < ?1)
         INSERT INTO ns_activity (activity_id, ns_id, id_kind, extra)
         SELECT unhex(printf('%032x', n)), printf('%024x', n), 0, jsonb('{\"timeStamp\":1}')
         FROM seq",
    )
    .bind(ROWS)
    .execute(&db.pool)
    .await
    .expect("seed ns_activity");
    db
}

fn store(db: &TestDb) -> ActivityStore {
    ActivityStore::new(
        db.pool.clone(),
        Clock::fixed(EpochMillis::new(END + 1)),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    )
}

fn created_at(op: CmpOp, ms: i64) -> Filter<NsActivityField> {
    Filter::Cmp {
        col: Field::Core(ActivityColumn::OccurredAt),
        op,
        value: Value::Instant(EpochMillis::new(ms)),
    }
}

/// R9: `find[created_at][$gte]=…&find[created_at][$lte]=…`, one day.
fn reporter_day() -> Filter<NsActivityField> {
    Filter::And(vec![
        created_at(CmpOp::Gte, END - DAY_MS),
        created_at(CmpOp::Lte, END),
    ])
}

/// The default GET: `created_at >= now - 4 days`.
fn default_window() -> Filter<NsActivityField> {
    created_at(CmpOp::Gte, END - FOUR_DAYS_MS)
}

fn windowed(term: Filter<NsActivityField>) -> Filter<NsActivityField> {
    Filter::And(vec![term, default_window()])
}

fn page(filter: Filter<NsActivityField>, dir: Dir, limit: u32) -> PageQuery<NsActivityField> {
    PageQuery {
        filter,
        visibility: Visibility::All,
        sort: vec![SortKey {
            dir,
            ..V1_DEFAULT_SORT
        }],
        limit,
        residual_leading_sort: false,
    }
}

async fn analyze(pool: &SqlitePool) {
    sqlx::query("ANALYZE").execute(pool).await.expect("ANALYZE");
}

async fn plan_page(
    pool: &SqlitePool,
    q: &PageQuery<NsActivityField>,
    after: Option<&Cursor>,
) -> String {
    let mut conn = pool.acquire().await.expect("acquire");
    explain_search_page::<NsActivityExt>(&mut conn, q, after).await
}

/// `a` is searched on the `occurred_at` range, `n` joined by its primary key, and no temp B-tree sorts the page.
fn assert_range_plan(plan: &str) {
    assert!(plan.contains(OCCURRED_AT_RANGE), "{plan}");
    assert!(plan.contains(NS_BY_PK), "{plan}");
    assert!(!plan.contains("USE TEMP B-TREE"), "{plan}");
    assert!(!plan.contains("SCAN "), "{plan}");
}

/// The first page and the keyset page at its real cursor, before and after `ANALYZE`.
async fn assert_page_plans(filter: Filter<NsActivityField>, dir: Dir, limit: u32) {
    let db = seeded().await;
    let q = page(filter, dir, limit);
    let cursor = store(&db)
        .search_page(&q, None, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("page 1")
        .next
        .expect("page 2 exists");
    for analyzed in [false, true] {
        if analyzed {
            analyze(&db.pool).await;
        }
        assert_range_plan(&plan_page(&db.pool, &q, None).await);
        assert_range_plan(&plan_page(&db.pool, &q, Some(&cursor)).await);
    }
    db.close().await;
}

#[tokio::test]
async fn explain_reporter_window_first_and_next_page() {
    assert_page_plans(reporter_day(), Dir::Desc, PAGE).await;
}

#[tokio::test]
async fn explain_default_window() {
    assert_page_plans(default_window(), Dir::Desc, PAGE).await;
}

/// v1-activity-008 shape: `kind` is applied to the rows in range.
#[tokio::test]
async fn explain_type_and_window() {
    let filter = windowed(Filter::Cmp {
        col: Field::Core(ActivityColumn::Kind),
        op: CmpOp::Eq,
        value: Value::Text("steps-total".to_owned()),
    });
    assert_page_plans(filter, Dir::Desc, SMALL_PAGE).await;
}

/// v1-activity-006 shape: the live expression is applied to the rows in range.
#[tokio::test]
async fn explain_is_valid_and_window() {
    let filter = windowed(Filter::Cmp {
        col: Field::Core(ActivityColumn::IsLive),
        op: CmpOp::Eq,
        value: Value::Bool(false),
    });
    assert_page_plans(filter, Dir::Desc, SMALL_PAGE).await;
}

/// D3: an ascending window keeps the index order (no temp B-tree).
#[tokio::test]
async fn explain_ascending_window() {
    assert_page_plans(default_window(), Dir::Asc, PAGE).await;
}

/// v1-activity-009: `find[_id]=<hex>` (no window) drives from the unique `ns_id_match` index; `a` by primary key.
#[tokio::test]
async fn explain_id_uses_ns_unique_index() {
    let db = seeded().await;
    let filter = Filter::Cmp {
        col: Field::Ext(NsActivityColumn::NsIdMatch),
        op: CmpOp::Eq,
        value: Value::Text(HEX_ID.to_owned()),
    };
    let q = page(filter, Dir::Desc, PAGE);
    let found = store(&db)
        .search_page(&q, None, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("page");
    assert_eq!(found.rows.len(), 1);
    for analyzed in [false, true] {
        if analyzed {
            analyze(&db.pool).await;
        }
        let plan = plan_page(&db.pool, &q, None).await;
        assert!(plan.contains(NS_BY_ID), "{plan}");
        assert!(plan.contains("SEARCH a USING "), "{plan}");
        assert!(!plan.contains("SCAN "), "{plan}");
    }
    db.close().await;
}
