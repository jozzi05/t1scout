//! `V1Entries::list` tests (#143 PR 2): type fill, 304, `count`, keyset paging across pages, the streamed body
//! (connection release, mid-stream failure, deadline) and the paths that ignore the query string. Synthetic values only.

use std::sync::Arc;
use std::time::Duration;

use axum::body::to_bytes;
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::id::IdSource;
use t1scout_core::test_db::capture_logs;
use t1scout_core::time::EpochMillis;
use tokio::time::Instant;

use super::V1Entries;
use super::list::ListSpec;
use super::tests::{Fx, HEX, T, open};
use crate::entries::EntriesStore;
use crate::ids::NsIdSource;
use crate::v1::V1Error;
use crate::v1::stream::{READ_DEADLINE, budget};

const MINUTE: i64 = 60_000;
const BODY_LIMIT: usize = 64 * 1024 * 1024;

/// JSON unless the test sends its own `Accept` (the v1 default is text, v1-entries-020).
fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
    let mut map = HeaderMap::new();
    map.insert(header::ACCEPT, HeaderValue::from_static("application/json"));
    for (name, value) in pairs {
        map.insert(*name, HeaderValue::from_str(value).expect("header"));
    }
    map
}

async fn list_with(
    entries: &V1Entries,
    spec: ListSpec,
    query: &str,
    pairs: &[(&'static str, &str)],
) -> Result<Response, V1Error> {
    Ok(entries
        .list(spec, query, &headers(pairs))
        .await?
        .into_response())
}

async fn list(fx: &Fx, spec: ListSpec, query: &str) -> Value {
    let response = list_with(&fx.entries, spec, query, &[])
        .await
        .expect("list");
    assert_eq!(response.status(), 200);
    let bytes = to_bytes(response.into_body(), BODY_LIMIT)
        .await
        .expect("body");
    serde_json::from_slice(&bytes).expect("JSON array")
}

fn dates(docs: &Value) -> Vec<i64> {
    docs.as_array()
        .expect("array")
        .iter()
        .map(|doc| doc["date"].as_i64().expect("date"))
        .collect()
}

/// `n` untyped-free `sgv` entries one minute apart, newest at `T`.
async fn seed_minutes(fx: &Fx, n: i64) {
    let docs: Vec<Value> = (0..n)
        .map(|i| json!({"type": "sgv", "sgv": 100 + i % 50, "date": T - i * MINUTE}))
        .collect();
    fx.post(&Value::Array(docs)).await;
}

// ---- type fill (v1-entries-011) ----

async fn seed_untyped(fx: &Fx) {
    fx.post(&json!([{"sgv": 120, "date": T, "_id": HEX}])).await;
}

#[tokio::test]
async fn plain_list_leaves_untyped_entries_untyped() {
    let fx = open().await;
    seed_untyped(&fx).await;
    let docs = list(&fx, ListSpec::All, "").await;
    assert!(docs[0].get("type").is_none(), "{docs}");
    fx.db.close().await;
}

#[tokio::test]
async fn current_types_an_untyped_entry_sgv() {
    let fx = open().await;
    seed_untyped(&fx).await;
    let docs = list(&fx, ListSpec::Current, "").await;
    assert_eq!(docs[0]["type"], "sgv");
    fx.db.close().await;
}

#[tokio::test]
async fn by_id_keeps_the_stored_type() {
    let fx = open().await;
    seed_untyped(&fx).await;
    let docs = list(&fx, ListSpec::from_path(HEX), "").await;
    assert_eq!(docs[0]["_id"], HEX);
    assert!(docs[0].get("type").is_none(), "{docs}");
    fx.db.close().await;
}

#[tokio::test]
async fn path_type_and_find_type_select_and_type_that_kind() {
    let fx = open().await;
    fx.seed().await;
    for (spec, query) in [
        (ListSpec::Type("mbg".to_owned()), ""),
        (ListSpec::All, "find[type]=mbg"),
        // v1-entries-002: the path type wins over `find[type]`.
        (ListSpec::Type("mbg".to_owned()), "find[type]=sgv"),
    ] {
        let docs = list(&fx, spec, query).await;
        assert_eq!(docs.as_array().expect("array").len(), 1, "{query}: {docs}");
        assert_eq!(docs[0]["type"], "mbg");
    }
    fx.db.close().await;
}

// ---- Last-Modified and 304 (v1-entries-014) ----

async fn status_with_since(fx: &Fx, since: Option<&str>) -> (u16, Option<String>) {
    let pairs: Vec<(&'static str, &str)> = since
        .map(|s| ("if-modified-since", s))
        .into_iter()
        .collect();
    let response = list_with(&fx.entries, ListSpec::All, "", &pairs)
        .await
        .expect("list");
    let modified = response
        .headers()
        .get(header::LAST_MODIFIED)
        .map(|v| v.to_str().expect("ascii").to_owned());
    (response.status().as_u16(), modified)
}

#[tokio::test]
async fn not_modified_when_since_is_not_older_than_the_newest_date() {
    let fx = open().await;
    // Newest at T + 500 ms: the header (whole seconds) equal to T is older, T + 1 s is not.
    fx.post(&json!([{"type": "sgv", "sgv": 100, "date": T + 500}]))
        .await;
    let (status, modified) = status_with_since(&fx, None).await;
    assert_eq!(
        (status, modified.as_deref()),
        (200, Some("Thu, 15 Jan 2026 08:00:00 GMT"))
    );
    assert_eq!(
        status_with_since(&fx, Some("Thu, 15 Jan 2026 08:00:00 GMT"))
            .await
            .0,
        200
    );
    assert_eq!(
        status_with_since(&fx, Some("Thu, 15 Jan 2026 08:00:01 GMT"))
            .await
            .0,
        304
    );
    assert_eq!(
        status_with_since(&fx, Some("Fri, 16 Jan 2026 08:00:00 GMT"))
            .await
            .0,
        304
    );
    assert_eq!(
        status_with_since(&fx, Some("Wed, 14 Jan 2026 08:00:00 GMT"))
            .await
            .0,
        200
    );
    fx.db.close().await;
}

#[tokio::test]
async fn not_modified_answers_no_body_and_keeps_last_modified() {
    let fx = open().await;
    fx.post(&json!([{"type": "sgv", "sgv": 100, "date": T}]))
        .await;
    let response = list_with(
        &fx.entries,
        ListSpec::All,
        "",
        &[("if-modified-since", "Thu, 15 Jan 2026 08:00:00 GMT")],
    )
    .await
    .expect("list");
    assert_eq!(response.status(), 304);
    assert!(response.headers().get(header::LAST_MODIFIED).is_some());
    assert!(response.headers().get(header::CONTENT_TYPE).is_none());
    let bytes = to_bytes(response.into_body(), BODY_LIMIT)
        .await
        .expect("body");
    assert!(bytes.is_empty());
    fx.db.close().await;
}

#[tokio::test]
async fn unparsable_or_iso_since_answers_200() {
    let fx = open().await;
    fx.post(&json!([{"type": "sgv", "sgv": 100, "date": T}]))
        .await;
    for since in ["garbage", "2027-01-01T00:00:00.000Z"] {
        assert_eq!(status_with_since(&fx, Some(since)).await.0, 200, "{since}");
    }
    fx.db.close().await;
}

#[tokio::test]
async fn empty_result_is_never_304_and_has_no_last_modified() {
    let fx = open().await;
    let (status, modified) = status_with_since(&fx, Some("Fri, 01 Jan 2100 00:00:00 GMT")).await;
    assert_eq!((status, modified), (200, None));
    fx.db.close().await;
}

#[tokio::test]
async fn newest_outside_the_http_date_range_is_never_304() {
    let fx = open().await;
    // A negative UTC year: no HTTP date.
    fx.post(&json!([{"type": "sgv", "sgv": 100, "date": -100_000_000_000_000_i64}]))
        .await;
    let response = list_with(
        &fx.entries,
        ListSpec::All,
        "find[date][$lt]=0",
        &[("if-modified-since", "Fri, 01 Jan 2100 00:00:00 GMT")],
    )
    .await
    .expect("list");
    assert_eq!(response.status(), 200);
    assert!(response.headers().get(header::LAST_MODIFIED).is_none());
    fx.db.close().await;
}

// ---- count, deprecation headers ----

#[tokio::test]
async fn default_count_is_ten_newest_first() {
    let fx = open().await;
    seed_minutes(&fx, 15).await;
    let docs = list(&fx, ListSpec::All, "").await;
    assert_eq!(
        dates(&docs),
        (0..10).map(|i| T - i * MINUTE).collect::<Vec<_>>()
    );
    fx.db.close().await;
}

#[tokio::test]
async fn follower_count_2880_reads_three_pages_without_gaps_or_repeats() {
    let fx = open().await;
    seed_minutes(&fx, 2_900).await;
    let docs = list(&fx, ListSpec::All, "count=2880").await;
    assert_eq!(
        dates(&docs),
        (0..2_880).map(|i| T - i * MINUTE).collect::<Vec<_>>()
    );
    fx.db.close().await;
}

#[tokio::test]
async fn equal_dates_across_a_page_boundary_are_neither_dropped_nor_repeated() {
    let fx = open().await;
    // 1 500 untyped entries on one `date`: the page boundary falls inside the tie, broken by the row id.
    let docs: Vec<Value> = (0..1_500)
        .map(|i| json!({"sgv": 100 + i % 50, "date": T}))
        .collect();
    fx.post(&Value::Array(docs)).await;
    let answer = list(&fx, ListSpec::All, "count=1500").await;
    let ids: std::collections::BTreeSet<&str> = answer
        .as_array()
        .expect("array")
        .iter()
        .map(|doc| doc["_id"].as_str().expect("_id"))
        .collect();
    assert_eq!(ids.len(), 1_500);
    fx.db.close().await;
}

#[tokio::test]
async fn count_zero_with_a_two_sided_window_is_unlimited_and_deprecated() {
    let fx = open().await;
    seed_minutes(&fx, 20).await;
    let query = format!(
        "count=0&find[date][$gte]={}&find[date][$lte]={T}",
        T - 14 * MINUTE
    );
    let response = list_with(&fx.entries, ListSpec::All, &query, &[])
        .await
        .expect("list");
    assert_eq!(response.headers()["deprecation"], "true");
    assert!(
        response.headers()[header::WARNING]
            .to_str()
            .expect("ascii")
            .contains("API_V1_COUNT_ZERO_WINDOW")
    );
    let bytes = to_bytes(response.into_body(), BODY_LIMIT)
        .await
        .expect("body");
    let docs: Value = serde_json::from_slice(&bytes).expect("json");
    assert_eq!(dates(&docs).len(), 15);
    fx.db.close().await;
}

#[tokio::test]
async fn leading_number_count_reads_the_number_and_is_deprecated() {
    let fx = open().await;
    seed_minutes(&fx, 10).await;
    let response = list_with(&fx.entries, ListSpec::All, "count=5%3Fx", &[])
        .await
        .expect("list");
    assert_eq!(response.headers()["deprecation"], "true");
    assert!(
        response.headers()[header::WARNING]
            .to_str()
            .expect("ascii")
            .contains("API_V1_COUNT_LEADING_NUMBER")
    );
    let bytes = to_bytes(response.into_body(), BODY_LIMIT)
        .await
        .expect("body");
    let docs: Value = serde_json::from_slice(&bytes).expect("json");
    assert_eq!(dates(&docs).len(), 5);
    fx.db.close().await;
}

#[tokio::test]
async fn huge_count_is_clamped_not_refused() {
    let fx = open().await;
    seed_minutes(&fx, 3).await;
    assert_eq!(
        dates(&list(&fx, ListSpec::All, "count=1000000").await).len(),
        3
    );
    fx.db.close().await;
}

#[tokio::test]
async fn query_auth_and_cache_buster_keys_are_ignored() {
    let fx = open().await;
    seed_minutes(&fx, 3).await;
    let docs = list(&fx, ListSpec::All, "rr=1&_=2&token=x&secret=y").await;
    assert_eq!(dates(&docs).len(), 3);
    fx.db.close().await;
}

// ---- sort ----

#[tokio::test]
async fn ascending_selects_the_oldest_and_answers_newest_first() {
    let fx = open().await;
    seed_minutes(&fx, 10).await;
    let docs = list(&fx, ListSpec::All, "count=3&sort[date]=1").await;
    assert_eq!(
        dates(&docs),
        vec![T - 7 * MINUTE, T - 8 * MINUTE, T - 9 * MINUTE]
    );
    fx.db.close().await;
}

#[tokio::test]
async fn ascending_is_one_page_at_most() {
    let fx = open().await;
    seed_minutes(&fx, 1_200).await;
    let docs = list(&fx, ListSpec::All, "count=1200&sort[date]=asc").await;
    let got = dates(&docs);
    assert_eq!(got.len(), 1_000);
    assert_eq!(got.last(), Some(&(T - 1_199 * MINUTE)));
    assert!(got.windows(2).all(|w| w[0] > w[1]));
    fx.db.close().await;
}

#[tokio::test]
async fn bad_sort_is_a_400() {
    let fx = open().await;
    let err = list_with(&fx.entries, ListSpec::All, "sort[sgv]=1", &[])
        .await
        .expect_err("400");
    assert_eq!(err.into_response().status(), 400);
    fx.db.close().await;
}

// ---- paths that ignore the query string ----

#[tokio::test]
async fn current_and_id_ignore_find_and_count() {
    let fx = open().await;
    fx.seed().await;
    let current = list(&fx, ListSpec::Current, "count=5&find[type]=sgv").await;
    assert_eq!(dates(&current), vec![T + 3 * MINUTE]);
    fx.post(&json!([{"type": "sgv", "sgv": 99, "date": T - MINUTE, "_id": HEX}]))
        .await;
    let by_id = list(&fx, ListSpec::from_path(HEX), "find[type]=mbg&count=x").await;
    assert_eq!(dates(&by_id), vec![T - MINUTE]);
    fx.db.close().await;
}

#[tokio::test]
async fn soft_deleted_id_is_not_found() {
    let fx = open().await;
    fx.post(&json!([{"type": "sgv", "sgv": 99, "date": T, "_id": HEX, "isValid": false}]))
        .await;
    assert_eq!(list(&fx, ListSpec::from_path(HEX), "").await, json!([]));
    fx.db.close().await;
}

#[test]
fn spec_from_path() {
    assert_eq!(ListSpec::from_path("current"), ListSpec::Current);
    assert_eq!(ListSpec::from_path(HEX), ListSpec::Id(HEX.to_owned()));
    let upper = HEX.to_ascii_uppercase();
    assert_eq!(ListSpec::from_path(&upper), ListSpec::Id(upper.clone()));
    for spec in [
        "sgv",
        "*",
        "0b9f3c2e-9a7d-4c1e-8f00-000000000001",
        "Current",
    ] {
        assert_eq!(
            ListSpec::from_path(spec),
            ListSpec::Type(spec.to_owned()),
            "{spec}"
        );
    }
}

// ---- the streamed body ----

#[tokio::test]
async fn text_rows_continue_across_pages() {
    let fx = open().await;
    seed_minutes(&fx, 1_001).await;
    let response = list_with(
        &fx.entries,
        ListSpec::All,
        "count=1001",
        &[("accept", "text/plain")],
    )
    .await
    .expect("list");
    let bytes = to_bytes(response.into_body(), BODY_LIMIT)
        .await
        .expect("body");
    let text = String::from_utf8(bytes.to_vec()).expect("utf8");
    assert_eq!(text.split("\r\n").count(), 1_001);
    assert!(!text.ends_with('\n'));
    assert!(text.split("\r\n").all(|row| row.split('\t').count() == 5));
    fx.db.close().await;
}

#[tokio::test]
async fn no_connection_is_held_between_pages() {
    let fx = open().await;
    seed_minutes(&fx, 1_500).await;
    let pool = t1scout_core::db::sqlite_pool_options()
        .max_connections(1)
        .connect_with((*fx.db.pool.connect_options()).clone())
        .await
        .expect("pool");
    let store = EntriesStore::new(
        pool.clone(),
        Clock::fixed(EpochMillis::new(T + 1_000)),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    );
    let entries = V1Entries::with_store(store, Clock::fixed(EpochMillis::new(T + 1_000)));
    let response = list_with(&entries, ListSpec::All, "count=1500", &[])
        .await
        .expect("list");
    // The first page is read and the body not yet consumed: the only connection is free.
    let free: i64 = tokio::time::timeout(
        Duration::from_secs(5),
        sqlx::query_scalar("SELECT 1").fetch_one(&pool),
    )
    .await
    .expect("connection free between pages")
    .expect("select");
    assert_eq!(free, 1);
    let bytes = to_bytes(response.into_body(), BODY_LIMIT)
        .await
        .expect("body");
    let docs: Value = serde_json::from_slice(&bytes).expect("json");
    assert_eq!(dates(&docs).len(), 1_500);
    pool.close().await;
    fx.db.close().await;
}

#[tokio::test]
async fn a_failed_page_aborts_the_body_without_the_closing_bracket() {
    let fx = open().await;
    seed_minutes(&fx, 1_500).await;
    let response = list_with(&fx.entries, ListSpec::All, "count=1500", &[])
        .await
        .expect("list");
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
    let text = logs.text();
    assert!(
        text.contains("v1 read failed after the first page"),
        "{text}"
    );
    assert!(text.contains("collection=\"entries\""), "{text}");
    // The closed pool fails the connection acquire: a `Db` error that carries no SQLite result code.
    assert!(text.contains("variant=\"Db\""), "{text}");
    assert!(!text.contains("code="), "{text}");
    assert!(text.contains("rows_sent=1000"), "{text}");
    fx.db.close().await;
}

#[tokio::test]
async fn the_deadline_aborts_the_body() {
    let fx = open().await;
    seed_minutes(&fx, 1_500).await;
    let response = list_with(&fx.entries, ListSpec::All, "count=1500", &[])
        .await
        .expect("list");
    tokio::time::pause();
    tokio::time::advance(READ_DEADLINE + Duration::from_secs(1)).await;
    let (logs, _guard) = capture_logs();
    let result = to_bytes(response.into_body(), BODY_LIMIT).await;
    assert!(result.is_err());
    let text = logs.text();
    assert!(
        text.contains("v1 read stopped at the 30 s deadline"),
        "{text}"
    );
    assert!(text.contains("collection=\"entries\""), "{text}");
    tokio::time::resume();
    fx.db.close().await;
}

#[tokio::test(start_paused = true)]
async fn statement_budget_is_the_time_left_at_most_ten_seconds() {
    let deadline = Instant::now() + READ_DEADLINE;
    assert_eq!(budget(deadline), Duration::from_secs(10));
    tokio::time::advance(Duration::from_secs(25)).await;
    assert_eq!(budget(deadline), Duration::from_secs(5));
    tokio::time::advance(Duration::from_secs(10)).await;
    assert_eq!(budget(deadline), Duration::ZERO);
}
