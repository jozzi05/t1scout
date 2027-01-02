//! EXPLAIN of the production device-status statements (engine `search_page` / `delete_where` over
//! [`NsDevicestatusExt`]) for directly built queries: window both directions, the pebble U3 / U6 shapes, a typed
//! child comparison, `_id` by hex and by UUID, and the delete subquery. Full and partial page (or chunk), before and
//! after `ANALYZE`. A child predicate must never turn the statement into a child-first scan. The seeded database and the
//! plan asserts are shared with the facade's EXPLAIN tests on `plan_read` (`v1/devicestatus_tests.rs`).

use std::sync::Arc;

use sqlx::SqlitePool;
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::devicestatus::DeviceStatusColumn;
use t1scout_core::id::IdSource;
use t1scout_core::query::test_support::{explain_delete_where, explain_search_page};
use t1scout_core::query::{
    CmpOp, Cursor, DEFAULT_STATEMENT_BUDGET, Dir, Field, Filter, MAX_DELETE_ROWS, PageQuery,
    SortKey, Value, Visibility,
};
use t1scout_core::test_db::{self, TestDb};
use t1scout_core::time::EpochMillis;

use super::DevicestatusStore;
use super::query::{DevicestatusField, NsDevicestatusColumn, NsDevicestatusExt, V1_DEFAULT_SORT};
use crate::ids::NsIdSource;

const T: i64 = 1_768_464_000_000;
/// 6 000 statuses at a 5-minute cadence: about 21 days, so the 4-day window holds 1 152 rows.
const ROWS: i64 = 6_000;
const STEP_MS: i64 = 300_000;
pub(crate) const END: i64 = T + (ROWS - 1) * STEP_MS;
pub(crate) const FOUR_DAYS_MS: i64 = 4 * 24 * 60 * 60 * 1_000;
const FULL_PAGE: u32 = 100;
const PARTIAL_PAGE: u32 = 10;
const PARTIAL_CHUNK: u32 = 10;
/// The ns id of row `n` is `printf('%024x', n)`.
pub(crate) const HEX_ID: &str = "000000000000000000000bb8";
pub(crate) const UUID: &str = "550e8400-e29b-41d4-a716-446655440000";

/// Prefix: page 2 adds the keyset range, so the search is `(recorded_at>? AND recorded_at<?)` there.
pub(crate) const RECORDED_AT_WINDOW: &str =
    "SEARCH d USING INDEX devicestatus_recorded_at (recorded_at>?";
pub(crate) const NS_BY_PK: &str =
    "SEARCH n USING INDEX sqlite_autoindex_ns_devicestatus_1 (devicestatus_id=?)";
pub(crate) const NS_BY_ID: &str = "SEARCH n USING INDEX ns_devicestatus_ns_id (ns_id_match=?)";

/// Every row has an ns row; every 2nd an uploader child, every 3rd a pump, every 4th a loop (every 8th enacted),
/// every 5th openaps. Generated values only.
pub(crate) async fn seeded() -> TestDb {
    let db = test_db::open().await;
    let statements = [
        "WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < ?1)
         INSERT INTO devicestatus (id, modified_at, server_created_at, deleted_at, recorded_at, utc_offset_min, device)
         SELECT CAST(printf('%016d', n) AS BLOB), ?2, ?2, CASE WHEN n % 50 = 0 THEN ?2 END, ?2 + (n - 1) * ?3, 0,
                'synthetic-uploader'
         FROM seq",
        "INSERT INTO ns_devicestatus (devicestatus_id, ns_id, id_kind, uploader_battery, original)
         SELECT id, printf('%024x', CAST(CAST(id AS TEXT) AS INTEGER)), 0,
                CASE WHEN CAST(CAST(id AS TEXT) AS INTEGER) % 7 = 0 THEN 60 END, jsonb('{}')
         FROM devicestatus",
        "INSERT INTO devicestatus_uploader (parent_id, battery)
         SELECT id, CAST(CAST(id AS TEXT) AS INTEGER) % 100 FROM devicestatus
         WHERE CAST(CAST(id AS TEXT) AS INTEGER) % 2 = 0",
        "INSERT INTO devicestatus_pump (parent_id, reservoir, battery_percent)
         SELECT id, 150.5, 80 FROM devicestatus WHERE CAST(CAST(id AS TEXT) AS INTEGER) % 3 = 0",
        "INSERT INTO devicestatus_loop (parent_id, iob, cob, enacted)
         SELECT id, 1.5, 20.0, CASE WHEN CAST(CAST(id AS TEXT) AS INTEGER) % 8 = 0 THEN 1 ELSE 0 END
         FROM devicestatus WHERE CAST(CAST(id AS TEXT) AS INTEGER) % 4 = 0",
        "INSERT INTO devicestatus_openaps (parent_id, iob)
         SELECT id, 0.5 FROM devicestatus WHERE CAST(CAST(id AS TEXT) AS INTEGER) % 5 = 0",
    ];
    for (i, sql) in statements.into_iter().enumerate() {
        let query = sqlx::query(sql);
        let query = if i == 0 {
            query.bind(ROWS).bind(T).bind(STEP_MS)
        } else {
            query
        };
        query.execute(&db.pool).await.expect("seed");
    }
    db
}

pub(crate) fn store(db: &TestDb) -> DevicestatusStore {
    DevicestatusStore::new(
        db.pool.clone(),
        Clock::fixed(EpochMillis::new(END + 1)),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    )
}

fn window() -> Filter<DevicestatusField> {
    Filter::Cmp {
        col: Field::Core(DeviceStatusColumn::RecordedAt),
        op: CmpOp::Gte,
        value: Value::Instant(EpochMillis::new(END - FOUR_DAYS_MS)),
    }
}

fn exists(col: DevicestatusField) -> Filter<DevicestatusField> {
    Filter::Exists { col, exists: true }
}

fn windowed(term: Filter<DevicestatusField>) -> Filter<DevicestatusField> {
    Filter::And(vec![term, window()])
}

pub(crate) fn ns_id(id: &str) -> Filter<DevicestatusField> {
    Filter::Cmp {
        col: Field::Ext(NsDevicestatusColumn::NsIdMatch),
        op: CmpOp::Eq,
        value: Value::Text(id.to_owned()),
    }
}

fn page(filter: Filter<DevicestatusField>, dir: Dir, limit: u32) -> PageQuery<DevicestatusField> {
    PageQuery {
        filter,
        visibility: Visibility::Live,
        sort: vec![SortKey {
            dir,
            ..V1_DEFAULT_SORT
        }],
        limit,
        residual_leading_sort: false,
    }
}

pub(crate) async fn analyze(pool: &SqlitePool) {
    sqlx::query("ANALYZE").execute(pool).await.expect("ANALYZE");
}

pub(crate) async fn plan_page(
    pool: &SqlitePool,
    q: &PageQuery<DevicestatusField>,
    after: Option<&Cursor>,
) -> String {
    let mut conn = pool.acquire().await.expect("acquire");
    explain_search_page::<NsDevicestatusExt>(&mut conn, q, after).await
}

async fn plan_delete(pool: &SqlitePool, filter: &Filter<DevicestatusField>, rows: u32) -> String {
    let mut conn = pool.acquire().await.expect("acquire");
    explain_delete_where::<NsDevicestatusExt>(&mut conn, filter, rows).await
}

/// No temp B-tree for the order, and `d` is driven by the expected access path (never a child-first scan).
pub(crate) fn assert_read_plan(plan: &str, drive: &str) {
    assert!(plan.contains(drive), "{plan}");
    assert!(!plan.contains("USE TEMP B-TREE"), "{plan}");
    assert!(!plan.contains("SCAN c"), "child-first scan: {plan}");
    assert!(
        !plan.contains("SCAN devicestatus_"),
        "child-first scan: {plan}"
    );
}

/// Child predicates search the child by its primary key, per parent row (`EXISTS` or a correlated subquery).
pub(crate) fn assert_child_by_pk(plan: &str) {
    assert!(plan.contains("SEARCH c "), "{plan}");
    assert!(plan.contains("USING PRIMARY KEY (parent_id=?)"), "{plan}");
    assert!(!plan.contains("SCAN c"), "{plan}");
}

/// Page 1 of a full page, page 2 at its real cursor, and a partial page; before and after `ANALYZE`.
async fn assert_page_plans<F>(filter: Filter<DevicestatusField>, dir: Dir, check: F)
where
    F: Fn(&str),
{
    let db = seeded().await;
    let full = page(filter.clone(), dir, FULL_PAGE);
    let cursor = store(&db)
        .search_page(&full, None, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("page 1")
        .next
        .expect("page 2 exists");
    let partial = page(filter, dir, PARTIAL_PAGE);
    for analyzed in [false, true] {
        if analyzed {
            analyze(&db.pool).await;
        }
        check(&plan_page(&db.pool, &full, None).await);
        check(&plan_page(&db.pool, &full, Some(&cursor)).await);
        check(&plan_page(&db.pool, &partial, None).await);
    }
    db.close().await;
}

/// A page that matches at most one row (`_id`): full and partial page, before and after `ANALYZE`.
async fn assert_single_page_plans<F>(filter: Filter<DevicestatusField>, check: F)
where
    F: Fn(&str),
{
    let db = seeded().await;
    for analyzed in [false, true] {
        if analyzed {
            analyze(&db.pool).await;
        }
        for limit in [FULL_PAGE, PARTIAL_PAGE] {
            check(&plan_page(&db.pool, &page(filter.clone(), Dir::Desc, limit), None).await);
        }
    }
    db.close().await;
}

/// Full and partial delete chunk, before and after `ANALYZE`.
pub(crate) async fn assert_delete_plans<F>(filter: Filter<DevicestatusField>, check: F)
where
    F: Fn(&str),
{
    let db = seeded().await;
    for analyzed in [false, true] {
        if analyzed {
            analyze(&db.pool).await;
        }
        check(&plan_delete(&db.pool, &filter, MAX_DELETE_ROWS).await);
        check(&plan_delete(&db.pool, &filter, PARTIAL_CHUNK).await);
    }
    db.close().await;
}

#[tokio::test]
async fn explain_window_descending() {
    assert_page_plans(window(), Dir::Desc, |plan| {
        assert_read_plan(plan, RECORDED_AT_WINDOW);
        assert!(plan.contains(NS_BY_PK), "{plan}");
    })
    .await;
}

#[tokio::test]
async fn explain_window_ascending() {
    assert_page_plans(window(), Dir::Asc, |plan| {
        assert_read_plan(plan, RECORDED_AT_WINDOW);
        assert!(plan.contains(NS_BY_PK), "{plan}");
    })
    .await;
}

/// Pebble U3: `find[$or][0][uploaderBattery][$exists]=true&find[$or][1][uploader][$exists]=true`.
#[tokio::test]
async fn explain_or_uploader_battery_uploader_exists() {
    let filter = windowed(Filter::Or(vec![
        exists(Field::Ext(NsDevicestatusColumn::UploaderBattery)),
        exists(Field::Core(DeviceStatusColumn::Uploader)),
    ]));
    assert_page_plans(filter, Dir::Desc, |plan| {
        assert_read_plan(plan, RECORDED_AT_WINDOW);
        assert_child_by_pk(plan);
    })
    .await;
}

/// Pebble U6: `find[loop.enacted][$exists]=true` (and `find[openaps][$exists]=true`, the same shape).
#[tokio::test]
async fn explain_loop_enacted_exists() {
    for col in [DeviceStatusColumn::LoopEnacted, DeviceStatusColumn::Openaps] {
        assert_page_plans(windowed(exists(Field::Core(col))), Dir::Desc, |plan| {
            assert_read_plan(plan, RECORDED_AT_WINDOW);
            assert_child_by_pk(plan);
        })
        .await;
    }
}

/// `find[uploader.battery][$lt]=40`: a scalar subquery on the child, the window still drives. 40 (not 20) so the
/// seeded window holds a second page.
#[tokio::test]
async fn explain_uploader_battery_scalar_subquery() {
    let filter = windowed(Filter::Cmp {
        col: Field::Core(DeviceStatusColumn::UploaderBattery),
        op: CmpOp::Lt,
        value: Value::Int(40),
    });
    assert_page_plans(filter, Dir::Desc, |plan| {
        assert_read_plan(plan, RECORDED_AT_WINDOW);
        assert_child_by_pk(plan);
    })
    .await;
}

/// `find[_id]=<24-hex>`: the unique `ns_id_match` index, no window.
#[tokio::test]
async fn explain_id_hex() {
    assert_single_page_plans(ns_id(HEX_ID), |plan| {
        assert!(plan.contains(NS_BY_ID), "{plan}");
        assert!(!plan.contains("SCAN "), "{plan}");
    })
    .await;
}

/// `find[_id]=<UUID>` (v1-query-071): `identifier` OR `ns_id_match`, no index on `identifier` until v3, so the
/// statement scans `d` in `recorded_at` order. Accepted at single-user scale; pinned here so a change is noticed.
#[tokio::test]
async fn explain_id_uuid_scan_is_pinned() {
    let filter = Filter::Or(vec![
        Filter::Cmp {
            col: Field::Ext(NsDevicestatusColumn::Identifier),
            op: CmpOp::Eq,
            value: Value::Text(UUID.to_owned()),
        },
        ns_id(UUID),
    ]);
    assert_single_page_plans(filter, |plan| {
        assert!(
            plan.contains("SCAN d USING INDEX devicestatus_recorded_at"),
            "{plan}"
        );
        assert!(plan.contains(NS_BY_PK), "{plan}");
        assert!(!plan.contains("USE TEMP B-TREE"), "{plan}");
    })
    .await;
}

/// The compat reset `DELETE /api/v1/devicestatus/*?find[created_at][$gte]=…` shape.
#[tokio::test]
async fn explain_delete_subquery_window() {
    assert_delete_plans(window(), |plan| {
        assert!(
            plan.contains("SEARCH d USING COVERING INDEX devicestatus_recorded_at (recorded_at>?)"),
            "{plan}"
        );
        assert!(!plan.contains("SCAN "), "{plan}");
    })
    .await;
}

/// `DELETE /api/v1/devicestatus/{id}`: the path id as an `_id` filter.
#[tokio::test]
async fn explain_delete_subquery_id_hex() {
    assert_delete_plans(ns_id(HEX_ID), |plan| {
        assert!(plan.contains(NS_BY_ID), "{plan}");
        assert!(!plan.contains("SCAN "), "{plan}");
    })
    .await;
}
