//! `V1Devicestatus::list`, `delete` and `plan_read` / `plan_delete` tests: `count`, window, `sort[created_at]`,
//! visibility, keyset pages of 100, failures before and after the first byte, and EXPLAIN of the statements the
//! surveyed clients' query strings produce. Generated values only.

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

use super::{PAGE_ROWS, V1Devicestatus, plan_delete, plan_read, read_failure};
use crate::devicestatus::explain_tests::{
    END, FOUR_DAYS_MS, HEX_ID, NS_BY_ID, NS_BY_PK, RECORDED_AT_WINDOW, UUID, analyze,
    assert_child_by_pk, assert_delete_plans, assert_read_plan, ns_id, plan_page, seeded, store,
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
            ParseError::BadSort {
                field: "created_at"
            },
            "{query}"
        );
    }
}

/// The 400 text names the devicestatus sort key, not entries' `sort[date]`.
#[test]
fn plan_read_sort_refusal_names_sort_created_at() {
    let err = plan_read("sort[date]=1", EpochMillis::new(NOW)).expect_err("sort[date]");
    assert_eq!(
        err.to_string(),
        "sort supports only one sort[created_at] key, with 1, -1, asc, desc, ascending or descending"
    );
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

// ---- plan_delete ----

fn delete_filter(query: &str, id: Option<&str>) -> Filter<DevicestatusField> {
    plan_delete(query, id, EpochMillis::new(NOW)).expect("plan")
}

/// v1-devicestatus-041: `/*` is the query's `find` alone (the runner reset shape lifts the window).
#[test]
fn plan_delete_star_uses_query_find() {
    let query = "find[created_at][$gte]=1970-01-01T00:00:00.000Z";
    let star = delete_filter(query, Some("*"));
    assert_eq!(star, delete_filter(query, None));
    assert!(!mentions(&star, &window_term(NOW)), "{star:?}");
    let windowed = delete_filter("find[device]=synthetic", Some("*"));
    assert!(mentions(&windowed, &window_term(NOW)), "{windowed:?}");
}

/// v1-devicestatus-041: `/*` drops a sent `find[_id]`, as Nightscout does.
#[test]
fn plan_delete_star_drops_find_id() {
    let star = delete_filter(&format!("find[_id]={HEX_ID}"), Some("*"));
    assert!(!mentions(&star, &ns_id(HEX_ID)), "{star:?}");
    assert!(mentions(&star, &window_term(NOW)), "{star:?}");
}

/// A path id without `find` is the `_id` filter alone: no window (v1-query-072).
#[test]
fn plan_delete_id_without_find_sets_id_filter() {
    let filter = delete_filter("", Some(HEX_ID));
    assert!(mentions(&filter, &ns_id(HEX_ID)), "{filter:?}");
    assert!(!mentions(&filter, &window_term(NOW)), "{filter:?}");
}

/// The path id is ANDed with the other `find` keys and lifts the window.
#[test]
fn plan_delete_id_with_find_ands_id() {
    let filter = delete_filter("find[device]=synthetic-1", Some(HEX_ID));
    assert!(
        matches!(&filter, Filter::And(parts) if parts.len() == 2),
        "{filter:?}"
    );
    assert!(mentions(&filter, &ns_id(HEX_ID)), "{filter:?}");
    assert!(!mentions(&filter, &window_term(NOW)), "{filter:?}");
}

/// `/{id}?find[_id][$in][]=…`: the path id replaces the sent `_id`, it is not ANDed with it.
#[test]
fn plan_delete_id_replaces_find_id() {
    let other = "000000000000000000000001";
    let filter = delete_filter(&format!("find[_id][$in][]={other}"), Some(HEX_ID));
    assert_eq!(filter, delete_filter("", Some(HEX_ID)));
}

/// v1-query-032: a bad `count` answers 400 on every DELETE; a valid one is accepted.
#[test]
fn plan_delete_bad_count_is_400() {
    for id in [None, Some("*"), Some(HEX_ID)] {
        let err = plan_delete("count=-1", id, EpochMillis::new(NOW)).expect_err("refused");
        assert!(matches!(err, ParseError::BadCountDelete), "{id:?}: {err:?}");
        plan_delete("count=1", id, EpochMillis::new(NOW)).expect("valid count");
    }
}

/// KD-1: a numeric `created_at` before 2000 (`find[created_at][$gte]=1970`) answers 400, on DELETE as on GET.
#[test]
fn plan_delete_numeric_created_at_before_2000_is_400() {
    let err = plan_delete(
        "find[created_at][$gte]=1970",
        Some("*"),
        EpochMillis::new(NOW),
    )
    .expect_err("refused");
    assert!(matches!(err, ParseError::BadDate), "{err:?}");
}

// ---- delete ----

#[tokio::test]
async fn delete_storage_failure_is_500_mongo_error_logged_once() {
    let fx = open().await;
    fx.seed_series(2).await;
    sqlx::query(
        "CREATE TRIGGER fail_delete BEFORE DELETE ON devicestatus BEGIN SELECT RAISE(ABORT, 't'); END",
    )
    .execute(&fx.db.pool)
    .await
    .expect("trigger");
    let (logs, guard) = capture_logs();
    let err = fx
        .facade
        .delete_id(
            test_audit_context(),
            "*",
            "find[created_at][$gte]=1970-01-01",
        )
        .await
        .err()
        .expect("trigger aborts");
    drop(guard);
    assert_eq!(
        err.status_and_body(),
        (
            500,
            json!({"status": 500, "message": "Mongo Error", "description": "storage error"})
        )
    );
    let text = logs.text();
    assert_eq!(text.matches("ERROR").count(), 1, "{text}");
    assert!(text.contains("delete-by-filter chunk failed"), "{text}");
    assert!(text.contains("DEBUG"), "{text}");
    fx.db.close().await;
}

/// v1-devicestatus-040: not 24-hex and not `*` → 400 before the query is read (a bad `count` loses).
#[tokio::test]
async fn delete_id_not_hex_is_400_before_the_query() {
    let fx = open().await;
    let err = fx
        .facade
        .delete_id(test_audit_context(), "abc", "count=-1")
        .await
        .err()
        .expect("refused");
    assert_eq!(
        err.status_and_body(),
        (
            400,
            json!({"status": 400, "message": "Invalid _id format", "description": "Must be 24-character hex string."})
        )
    );
    fx.db.close().await;
}

// ---- EXPLAIN of the production `plan_delete` filter (full and partial chunk) ----

/// The reset shape `DELETE /api/v1/devicestatus/*?find[created_at][$gte]=1970-01-01T00:00:00.000Z`.
#[tokio::test]
async fn explain_delete_reset_1970() {
    let filter = plan_delete(
        "find[created_at][$gte]=1970-01-01T00:00:00.000Z",
        Some("*"),
        EpochMillis::new(END + 1),
    )
    .expect("plan");
    assert_delete_plans(filter, |plan| {
        assert!(
            plan.contains("SEARCH d USING COVERING INDEX devicestatus_recorded_at (recorded_at>?)"),
            "{plan}"
        );
        assert!(!plan.contains("SCAN "), "{plan}");
    })
    .await;
}

/// `DELETE /api/v1/devicestatus/{id}` without `find`: the unique `ns_id_match` index.
#[tokio::test]
async fn explain_delete_id_without_find() {
    let filter = plan_delete("", Some(HEX_ID), EpochMillis::new(END + 1)).expect("plan");
    assert_delete_plans(filter, |plan| {
        assert!(plan.contains(NS_BY_ID), "{plan}");
        assert!(!plan.contains("SCAN "), "{plan}");
    })
    .await;
}

#[path = "devicestatus_credentials_tests.rs"]
mod credentials;
