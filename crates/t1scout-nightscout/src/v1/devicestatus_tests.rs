//! `V1Devicestatus::list` and `plan_read` tests: `count`, window, `sort[created_at]`, visibility, keyset pages of 100,
//! failures before and after the first byte, and EXPLAIN of the statements the surveyed clients' query strings
//! produce. Generated values only.

use std::sync::Arc;
use std::time::Duration;

use axum::body::to_bytes;
use axum::response::IntoResponse;
use serde_json::{Value, json};
use t1scout_core::audit::test_audit_context;
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::devicestatus::DeviceStatusColumn;
use t1scout_core::id::IdSource;
use t1scout_core::query::{
    CmpOp, DEFAULT_STATEMENT_BUDGET, Dir, Field, Filter, QueryError, Value as QueryValue,
    Visibility,
};
use t1scout_core::test_db::{self, TestDb, capture_logs};
use t1scout_core::time::{DocInstant, EpochMillis};

use super::{PAGE_ROWS, V1Devicestatus, plan_read, read_failure};
use crate::devicestatus::explain_tests::{
    END, FOUR_DAYS_MS, HEX_ID, NS_BY_ID, NS_BY_PK, RECORDED_AT_WINDOW, UUID, analyze,
    assert_child_by_pk, assert_read_plan, plan_page, seeded, store,
};
use crate::devicestatus::query::DevicestatusField;
use crate::devicestatus::{
    DevicestatusStore, NsDevicestatusError, prepare_v1_devicestatus_post_sync,
};
use crate::ids::NsIdSource;
use crate::v1::V1Error;
use crate::v1::stream::READ_DEADLINE;
use crate::v1_query::{COUNT_CLAMP, ParseError};

/// 2026-01-15T08:00:00.000Z.
const T: i64 = 1_768_464_000_000;
const NOW: i64 = T + 60_000;
const STEP_MS: i64 = 300_000;
const BODY_LIMIT: usize = 64 * 1024 * 1024;

struct Fx {
    db: TestDb,
    store: DevicestatusStore,
    facade: V1Devicestatus,
}

async fn open() -> Fx {
    let db = test_db::open().await;
    let clock = Clock::fixed(EpochMillis::new(NOW));
    let store = DevicestatusStore::new(
        db.pool.clone(),
        clock.clone(),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    );
    let facade = V1Devicestatus::with_store(store.clone(), clock);
    Fx { db, store, facade }
}

fn iso(ms: i64) -> String {
    crate::doc::iso_utc(ms)
}

impl Fx {
    /// Stores `docs` through the v1 write path (one batch, ids ascending in order).
    async fn seed(&self, docs: Vec<Value>) {
        let body = Value::Array(docs).to_string();
        let now = DocInstant::new(NOW).expect("now");
        let prepared = prepare_v1_devicestatus_post_sync(body.as_bytes(), now).expect("prepare");
        self.store
            .write_v1(test_audit_context(), prepared)
            .await
            .expect("write");
    }

    /// `n` statuses five minutes apart, newest at `T`, `device` numbered from the newest.
    async fn seed_series(&self, n: i64) {
        let docs = (0..n)
            .map(
                |i| json!({"device": format!("synthetic-{i}"), "created_at": iso(T - i * STEP_MS)}),
            )
            .collect();
        self.seed(docs).await;
    }

    async fn list(&self, query: &str) -> Value {
        let response = self.facade.list(query).await.expect("list").into_response();
        assert_eq!(response.status(), 200);
        let bytes = to_bytes(response.into_body(), BODY_LIMIT)
            .await
            .expect("body");
        serde_json::from_slice(&bytes).expect("JSON array")
    }
}

fn devices(docs: &Value) -> Vec<&str> {
    docs.as_array()
        .expect("array")
        .iter()
        .map(|doc| doc["device"].as_str().expect("device"))
        .collect()
}

fn plan(query: &str) -> super::Selection {
    plan_read(query, EpochMillis::new(NOW)).expect("plan").0
}

fn window_term(now: i64) -> Filter<DevicestatusField> {
    Filter::Cmp {
        col: Field::Core(DeviceStatusColumn::RecordedAt),
        op: CmpOp::Gte,
        value: QueryValue::Instant(EpochMillis::new(now - FOUR_DAYS_MS)),
    }
}

/// `filter` is `needle` or has it in an `And` / `Or` / `Not`.
fn mentions(filter: &Filter<DevicestatusField>, needle: &Filter<DevicestatusField>) -> bool {
    filter == needle
        || match filter {
            Filter::And(parts) | Filter::Or(parts) => parts.iter().any(|p| mentions(p, needle)),
            Filter::Not(inner) => mentions(inner, needle),
            _ => false,
        }
}

fn query_error_body() -> Value {
    json!({"status": 500, "message": "Query Error", "description": "storage error"})
}

// ---- plan_read ----

#[test]
fn plan_read_default_count_is_10() {
    let selection = plan("");
    assert_eq!(selection.rows, 10);
    assert_eq!(selection.query.filter, window_term(NOW));
    assert_eq!(selection.query.visibility, Visibility::Live);
}

/// v1-query-035: `count=0` with both `created_at` bounds reads everything, with the deprecation headers.
#[test]
fn plan_read_count_zero_two_sided_is_unlimited() {
    let query = format!(
        "count=0&find[created_at][$gte]={}&find[created_at][$lte]={}",
        iso(T - FOUR_DAYS_MS),
        iso(T)
    );
    let (selection, deprecation) = plan_read(&query, EpochMillis::new(NOW)).expect("plan");
    assert_eq!(selection.rows, COUNT_CLAMP);
    assert!(deprecation.count_zero);
    assert!(!mentions(&selection.query.filter, &window_term(NOW)));
}

/// v1-devicestatus-003: without a `created_at` or `_id` constraint, the 4-day window applies.
#[test]
fn plan_read_adds_4_day_window() {
    for query in [
        "count=5",
        "find[device]=synthetic",
        "find[uploader.battery][$lt]=20",
    ] {
        let selection = plan(query);
        assert!(
            mentions(&selection.query.filter, &window_term(NOW)),
            "{query}: {:?}",
            selection.query.filter
        );
    }
}

/// v1-query-072: `_id` lifts the window.
#[test]
fn plan_read_find_id_has_no_window() {
    let selection = plan(&format!("find[_id]={HEX_ID}"));
    assert!(
        !mentions(&selection.query.filter, &window_term(NOW)),
        "{:?}",
        selection.query.filter
    );
}

/// D1 (pebble U6 `find[loop.failureReason][$not][$exists]=true`): `$not` stays refused, v1-query-042's body.
#[test]
fn plan_read_refuses_not_operator() {
    let err = plan_read(
        "find[loop.failureReason][$not][$exists]=true&count=1",
        EpochMillis::new(NOW),
    )
    .expect_err("refused");
    assert!(
        matches!(err, ParseError::UnsupportedOperator { .. }),
        "{err:?}"
    );
    assert!(err.body().message.starts_with("Query operator $not"));
}

#[test]
fn plan_read_sort_created_at_both_directions() {
    for (query, dir) in [
        ("", Dir::Desc),
        ("sort[created_at]=1", Dir::Asc),
        ("sort[created_at]=asc", Dir::Asc),
        ("sort[created_at]=-1", Dir::Desc),
        ("sort[created_at]=DESCENDING", Dir::Desc),
    ] {
        let sort = plan(query).query.sort;
        assert_eq!(sort.len(), 1, "{query}");
        assert_eq!(sort[0].dir, dir, "{query}");
        assert_eq!(sort[0].col, Field::Core(DeviceStatusColumn::RecordedAt));
    }
}

#[test]
fn plan_read_sort_other_field_is_400() {
    for query in [
        "sort[date]=1",
        "sort[created_at]=1&sort[device]=1",
        "sort[created_at]=up",
    ] {
        assert_eq!(
            plan_read(query, EpochMillis::new(NOW)).expect_err(query),
            ParseError::BadSort,
            "{query}"
        );
    }
}

/// No `Last-Modified` (v1-devicestatus-007) and no reversal, so an ascending read is not capped (unlike KD-89).
#[test]
fn plan_read_ascending_is_not_capped() {
    assert_eq!(plan("sort[created_at]=1&count=5000").rows, 5_000);
}

// ---- list ----

/// v1-devicestatus-003: newest `created_at` first; equal times by id, newest id first.
#[tokio::test]
async fn list_is_newest_created_at_first_ties_by_id() {
    let fx = open().await;
    fx.seed(vec![
        json!({"device": "synthetic-old", "created_at": iso(T - STEP_MS)}),
        json!({"device": "synthetic-tie-1", "created_at": iso(T)}),
        json!({"device": "synthetic-tie-2", "created_at": iso(T)}),
    ])
    .await;
    let docs = fx.list("").await;
    assert_eq!(
        devices(&docs),
        ["synthetic-tie-2", "synthetic-tie-1", "synthetic-old"]
    );
    fx.db.close().await;
}

#[tokio::test]
async fn list_ascending_answers_oldest_first() {
    let fx = open().await;
    fx.seed_series(3).await;
    let docs = fx.list("sort[created_at]=1").await;
    assert_eq!(
        devices(&docs),
        ["synthetic-2", "synthetic-1", "synthetic-0"]
    );
    fx.db.close().await;
}

/// v1-query-090: a status stored with `isValid: false` is soft-deleted and read only when `find[isValid]` is named.
#[tokio::test]
async fn list_hides_soft_deleted_unless_is_valid_named() {
    let fx = open().await;
    fx.seed(vec![
        json!({"device": "synthetic-live", "created_at": iso(T)}),
        json!({"device": "synthetic-hidden", "created_at": iso(T - STEP_MS), "isValid": false}),
    ])
    .await;
    assert_eq!(devices(&fx.list("").await), ["synthetic-live"]);
    let hidden = fx.list("find[isValid]=false").await;
    assert_eq!(devices(&hidden), ["synthetic-hidden"]);
    assert_eq!(hidden[0]["isValid"], false);
    fx.db.close().await;
}

/// 250 rows: three pages of 100, 100 and 50, one array without gaps or repeats.
#[tokio::test]
async fn list_streams_several_pages_as_one_array() {
    let fx = open().await;
    fx.seed_series(250).await;
    let response = fx
        .facade
        .list("count=1000")
        .await
        .expect("list")
        .into_response();
    let mut body = response.into_body().into_data_stream();
    let mut frames = Vec::new();
    while let Some(frame) = futures_util::StreamExt::next(&mut body).await {
        frames.push(frame.expect("frame"));
    }
    assert_eq!(frames.len(), 3);
    let bytes: Vec<u8> = frames.concat();
    let docs: Value = serde_json::from_slice(&bytes).expect("JSON array");
    let expected: Vec<String> = (0..250).map(|i| format!("synthetic-{i}")).collect();
    assert_eq!(devices(&docs), expected);
    assert_eq!(PAGE_ROWS, 100);
    fx.db.close().await;
}

#[tokio::test]
async fn list_storage_failure_before_first_byte_is_500_query_error() {
    let fx = open().await;
    fx.db.pool.close().await;
    let (logs, guard) = capture_logs();
    let err = fx.facade.list("count=1").await.err().expect("fails");
    drop(guard);
    assert_eq!(err.status_and_body(), (500, query_error_body()));
    let text = logs.text();
    assert_eq!(text.matches("ERROR").count(), 1, "{text}");
    assert!(text.contains("v1 devicestatus read failed"), "{text}");
    assert!(text.contains("variant=\"Db\""), "{text}");
    fx.db.close().await;
}

/// A statement timeout can't be forced on a fast test database, so the store error is mapped directly.
#[test]
fn list_timeout_before_first_byte_is_500_query_error() {
    let (logs, guard) = capture_logs();
    let err = read_failure(NsDevicestatusError::from(QueryError::Timeout));
    drop(guard);
    assert_eq!(err.status_and_body(), (500, query_error_body()));
    let text = logs.text();
    assert_eq!(text.matches("ERROR").count(), 1, "{text}");
    assert!(text.contains("variant=\"Query(Timeout)\""), "{text}");
}

/// Our own clamp is a bug (500), a client cap a 400.
#[test]
fn read_failure_maps_engine_refusals() {
    use t1scout_core::query::InvalidQuery;
    let bug = read_failure(QueryError::Invalid(InvalidQuery::Limit).into());
    assert_eq!(bug.status_and_body(), (500, query_error_body()));
    let refused = read_failure(QueryError::Invalid(InvalidQuery::TooManyBinds).into());
    assert!(matches!(refused, V1Error::Query(_)), "{refused:?}");
}

#[tokio::test]
async fn list_aborts_after_first_byte_on_page_failure() {
    let fx = open().await;
    fx.seed_series(250).await;
    let response = fx
        .facade
        .list("count=1000")
        .await
        .expect("list")
        .into_response();
    fx.db.pool.close().await;
    let (logs, _guard) = capture_logs();
    let mut body = response.into_body().into_data_stream();
    let mut sent = Vec::new();
    let mut failed = false;
    while let Some(frame) = futures_util::StreamExt::next(&mut body).await {
        match frame {
            Ok(bytes) => sent.extend_from_slice(&bytes),
            Err(_) => failed = true,
        }
    }
    assert!(failed, "the body ends with an error");
    assert!(sent.starts_with(b"[") && !sent.ends_with(b"]"));
    assert!(serde_json::from_slice::<Value>(&sent).is_err());
    let text = logs.text();
    assert!(
        text.contains("v1 read failed after the first page"),
        "{text}"
    );
    assert!(text.contains("collection=\"devicestatus\""), "{text}");
    assert!(text.contains("rows_sent=100"), "{text}");
    fx.db.close().await;
}

#[tokio::test]
async fn list_aborts_at_deadline() {
    let fx = open().await;
    fx.seed_series(250).await;
    let response = fx
        .facade
        .list("count=1000")
        .await
        .expect("list")
        .into_response();
    tokio::time::pause();
    tokio::time::advance(READ_DEADLINE + Duration::from_secs(1)).await;
    let (logs, _guard) = capture_logs();
    assert!(to_bytes(response.into_body(), BODY_LIMIT).await.is_err());
    let text = logs.text();
    assert!(
        text.contains("v1 read stopped at the 30 s deadline"),
        "{text}"
    );
    assert!(text.contains("collection=\"devicestatus\""), "{text}");
    tokio::time::resume();
    fx.db.close().await;
}

// ---- EXPLAIN of the production `plan_read` statement (seeded: 6 000 statuses, 5-minute cadence) ----

/// Page 1 at the planned limit and at a full page, page 2 at its real cursor when there is one; before and after
/// `ANALYZE`. Returns whether there was a page 2.
async fn assert_read_plans<F>(query: &str, check: F) -> bool
where
    F: Fn(&str),
{
    let db = seeded().await;
    let selection = plan_read(query, EpochMillis::new(END + 1)).expect("plan").0;
    let mut planned = selection.query.clone();
    planned.limit = selection.rows.min(PAGE_ROWS);
    let mut full = selection.query;
    full.limit = PAGE_ROWS;
    let cursor = store(&db)
        .search_page(&full, None, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("page 1")
        .next;
    for analyzed in [false, true] {
        if analyzed {
            analyze(&db.pool).await;
        }
        check(&plan_page(&db.pool, &planned, None).await);
        check(&plan_page(&db.pool, &full, None).await);
        if let Some(cursor) = &cursor {
            check(&plan_page(&db.pool, &full, Some(cursor)).await);
        }
    }
    db.close().await;
    cursor.is_some()
}

fn window_plan(plan: &str) {
    assert_read_plan(plan, RECORDED_AT_WINDOW);
    assert!(plan.contains(NS_BY_PK), "{plan}");
}

fn child_plan(plan: &str) {
    window_plan(plan);
    assert_child_by_pk(plan);
}

/// `created_at` bounds inside the seeded series.
fn two_sided(lower: &str, upper: &str, from_day: i64, to_day: i64, count: u32) -> String {
    const DAY: i64 = 24 * 60 * 60 * 1_000;
    format!(
        "find[created_at][{lower}]={}&find[created_at][{upper}]={}&count={count}",
        iso(END - from_day * DAY),
        iso(END - to_day * DAY)
    )
}

/// xDrip+ follower F4.
#[tokio::test]
async fn explain_xdrip_f4_count_1() {
    assert_read_plans("count=1", window_plan).await;
}

/// Nightguard N13.
#[tokio::test]
async fn explain_nightguard_n13_count_5() {
    assert_read_plans("count=5", window_plan).await;
}

/// xDrip4iOS X13: no query string, default count.
#[tokio::test]
async fn explain_xdrip4ios_x13_no_query() {
    assert_read_plans("", window_plan).await;
}

/// xDrip4iOS X16: one day, `$gte` / `$lt`, `count=1000`.
#[tokio::test]
async fn explain_xdrip4ios_x16_two_sided() {
    assert_read_plans(&two_sided("$gte", "$lt", 10, 9, 1_000), |plan| {
        assert_read_plan(
            plan,
            "SEARCH d USING INDEX devicestatus_recorded_at (recorded_at>? AND recorded_at<?)",
        );
    })
    .await;
}

/// Nightscout Reporter R8: two weeks, `$gte` / `$lte`, `count=100000`; page 2 adds the keyset bound.
#[tokio::test]
async fn explain_reporter_r8_two_sided_page_2() {
    let page_2 = assert_read_plans(&two_sided("$gte", "$lte", 18, 4, 100_000), |plan| {
        assert_read_plan(
            plan,
            "SEARCH d USING INDEX devicestatus_recorded_at (recorded_at>? AND recorded_at<?)",
        );
    })
    .await;
    assert!(page_2, "page 2 was planned");
}

/// Pebble U3.
#[tokio::test]
async fn explain_pebble_u3_or_exists() {
    assert_read_plans(
        "find[$or][0][uploaderBattery][$exists]=true&find[$or][1][uploader][$exists]=true&count=5",
        child_plan,
    )
    .await;
}

/// Pebble U6.
#[tokio::test]
async fn explain_pebble_u6_openaps_exists() {
    assert_read_plans("find[openaps][$exists]=true&count=5", child_plan).await;
}

/// Pebble U6.
#[tokio::test]
async fn explain_pebble_u6_loop_enacted() {
    assert_read_plans("find[loop.enacted][$exists]=true&count=5", child_plan).await;
}

/// Typed child filter (v1-devicestatus-004): a scalar subquery per row, the window still drives.
#[tokio::test]
async fn explain_uploader_battery_lt() {
    assert_read_plans("find[uploader.battery][$lt]=40&count=200", child_plan).await;
}

/// v1-query-072: the unique `ns_id_match` index, no window.
#[tokio::test]
async fn explain_find_id_hex() {
    assert_read_plans(&format!("find[_id]={HEX_ID}"), |plan| {
        assert!(plan.contains(NS_BY_ID), "{plan}");
        assert!(!plan.contains("SCAN "), "{plan}");
        assert!(!plan.contains("USE TEMP B-TREE"), "{plan}");
    })
    .await;
}

/// v1-query-071: `identifier` OR `ns_id_match`, no window. `ns_devicestatus.identifier` has no index until v3, so the
/// statement scans every status in `recorded_at` order (D8); pinned so a change is noticed.
#[tokio::test]
async fn explain_find_id_uuid() {
    assert_read_plans(&format!("find[_id]={UUID}"), |plan| {
        assert!(
            plan.contains("SCAN d USING INDEX devicestatus_recorded_at"),
            "{plan}"
        );
        assert!(plan.contains(NS_BY_PK), "{plan}");
        assert!(!plan.contains("USE TEMP B-TREE"), "{plan}");
    })
    .await;
}

#[tokio::test]
async fn explain_sort_ascending() {
    assert_read_plans("sort[created_at]=1&count=200", window_plan).await;
}
