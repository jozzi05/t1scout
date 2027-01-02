//! Body credentials inside v1 entries (KD-97): `token` / `secret` sent as fields of a record are never stored,
//! echoed, read back, logged, put in an error, an audit row or a change event. Generated values only.

use axum::http::{Method, Request, StatusCode};
use serde_json::{Value, json};
use t1scout_core::test_db::capture_trace_logs;
use tower::ServiceExt;

use t1scout_core::audit::test_audit_context;
use t1scout_core::time::EpochMillis;
use t1scout_nightscout::legacy::{Flag, Group, Switch};

use super::{FULL, Harness, T, answer, get_json, now_ms};

const TOKEN: &str = "tok-canary-537";
const SECRET: &str = "sec-canary-537";

/// A record with both credentials and an unknown field the pipeline must keep.
fn record(sgv: i64, date: i64) -> Value {
    json!({
        "type": "sgv",
        "sgv": sgv,
        "date": date,
        "token": TOKEN,
        "device": "synthetic-cgm",
        "secret": SECRET,
        "xDripCustom": {"calibration": "synthetic", "n": sgv}
    })
}

fn assert_clean(docs: &Value, what: &str) {
    let text = docs.to_string();
    assert!(
        !text.contains(TOKEN) && !text.contains(SECRET),
        "{what}: {text}"
    );
    for doc in docs.as_array().expect("array") {
        assert!(doc.get("token").is_none(), "{what}: {doc}");
        assert!(doc.get("secret").is_none(), "{what}: {doc}");
    }
}

impl Harness {
    async fn stored_extras(&self) -> Vec<Option<String>> {
        sqlx::query_scalar("SELECT json(extra) FROM ns_entries ORDER BY entry_id")
            .fetch_all(self.store.pool())
            .await
            .expect("extras")
    }

    /// Rows of `table` with a column that, as text, contains a canary.
    async fn canary_hits(&self, table: &str) -> i64 {
        let columns: Vec<String> =
            sqlx::query_scalar("SELECT name FROM pragma_table_info(?) ORDER BY cid")
                .bind(table)
                .fetch_all(self.store.pool())
                .await
                .expect("columns");
        let test = columns
            .iter()
            .map(|c| {
                format!("instr(CAST(\"{c}\" AS TEXT), ?1) OR instr(CAST(\"{c}\" AS TEXT), ?2)")
            })
            .collect::<Vec<_>>()
            .join(" OR ");
        sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT count(*) FROM {table} WHERE {test}"
        )))
        .bind(TOKEN)
        .bind(SECRET)
        .fetch_one(self.store.pool())
        .await
        .expect("hits")
    }

    async fn serve_api_secret_header(&self) {
        for switch in [
            Switch::Group(Group::ApiSecret),
            Switch::Flag(Flag::ApiSecretHeader),
        ] {
            self.state
                .legacy_flags()
                .set(switch, true, test_audit_context(), EpochMillis::new(T))
                .await
                .expect("flag");
        }
    }

    async fn post_with_header(&self, body: &Value) -> super::Answer {
        let request = Request::builder()
            .method(Method::POST)
            .uri("/api/v1/entries")
            .header("api-secret", FULL)
            .header("content-type", "application/json")
            .body(axum::body::Body::from(body.to_string()))
            .expect("request");
        answer(
            self.app()
                .oneshot(request)
                .await
                .expect("router should respond"),
        )
        .await
    }
}

fn assert_stored_clean(extras: &[Option<String>], expected: usize) {
    assert_eq!(extras.len(), expected);
    for extra in extras {
        let extra: Value = serde_json::from_str(extra.as_deref().expect("extra")).expect("json");
        assert!(
            extra.get("token").is_none() && extra.get("secret").is_none(),
            "{extra}"
        );
        assert!(extra.get("xDripCustom").is_some(), "{extra}");
    }
}

#[tokio::test]
async fn every_record_of_a_query_token_post_is_stored_and_read_without_credentials() {
    let h = Harness::open(true).await;
    let now = now_ms();
    let body = json!([record(120, now - 60_000), record(121, now)]);
    let posted = h.post(FULL, &body).await;
    assert_eq!(posted.status, StatusCode::OK);
    assert_clean(&posted.body, "echo");
    assert_eq!(
        posted.body[1]["xDripCustom"],
        json!({"calibration": "synthetic", "n": 121})
    );
    assert_stored_clean(&h.stored_extras().await, 2);

    let list = get_json(&h, "/api/v1/entries.json").await;
    assert_eq!(list.status, StatusCode::OK);
    assert_eq!(list.body.as_array().map(Vec::len), Some(2));
    assert_clean(&list.body, "entries.json");
    for doc in list.body.as_array().expect("array") {
        assert!(doc["xDripCustom"]["calibration"] == "synthetic", "{doc}");
    }
    let current = get_json(&h, "/api/v1/entries/current.json").await;
    assert_eq!(current.status, StatusCode::OK);
    assert_clean(&current.body, "current.json");
    assert_eq!(
        current.body[0]["xDripCustom"],
        json!({"calibration": "synthetic", "n": 121})
    );
}

#[tokio::test]
async fn an_api_secret_header_post_is_stored_without_credentials() {
    let h = Harness::open(true).await;
    h.serve_api_secret_header().await;
    let now = now_ms();
    let posted = h
        .post_with_header(&json!([record(120, now - 60_000), record(121, now)]))
        .await;
    assert_eq!(posted.status, StatusCode::OK, "{}", posted.body);
    assert_clean(&posted.body, "echo");
    assert_stored_clean(&h.stored_extras().await, 2);
}

#[tokio::test]
async fn a_merging_post_stores_no_credentials() {
    let h = Harness::open(true).await;
    let now = now_ms();
    let first = json!([{"type": "sgv", "sgv": 120, "date": now, "xDripCustom": {"n": 1}}]);
    assert_eq!(h.post(FULL, &first).await.status, StatusCode::OK);
    let mut again = record(120, now);
    again["xDripCustom2"] = json!("second");
    let merged = h.post(FULL, &json!([again])).await;
    assert_eq!(merged.status, StatusCode::OK);
    assert_clean(&merged.body, "merge echo");

    let extras = h.stored_extras().await;
    assert_eq!(extras.len(), 1);
    let extra: Value = serde_json::from_str(extras[0].as_deref().expect("extra")).expect("json");
    assert_eq!(
        extra,
        json!({"xDripCustom": {"calibration": "synthetic", "n": 120}, "xDripCustom2": "second"})
    );
    let list = get_json(&h, "/api/v1/entries.json").await;
    assert_clean(&list.body, "entries.json");
    assert_eq!(list.body[0]["xDripCustom2"], "second");
}

#[tokio::test]
async fn a_row_stored_before_the_fix_is_read_without_them_and_a_merge_removes_them() {
    let h = Harness::open(true).await;
    let now = now_ms();
    let first = json!([{"type": "sgv", "sgv": 120, "date": now, "keep": 1}]);
    assert_eq!(h.post(FULL, &first).await.status, StatusCode::OK);
    sqlx::query(
        "UPDATE ns_entries SET extra = jsonb(json_object('token', ?1, 'keep', 1, 'secret', ?2))",
    )
    .bind(TOKEN)
    .bind(SECRET)
    .execute(h.store.pool())
    .await
    .expect("pre-fix row");

    for uri in ["/api/v1/entries.json", "/api/v1/entries/current.json"] {
        let read = get_json(&h, uri).await;
        assert_eq!(read.status, StatusCode::OK);
        assert_clean(&read.body, uri);
        assert_eq!(read.body[0]["keep"], 1, "{uri}");
    }

    let merge = json!([{"type": "sgv", "sgv": 120, "date": now, "other": 2}]);
    assert_eq!(h.post(FULL, &merge).await.status, StatusCode::OK);
    let extras = h.stored_extras().await;
    let extra: Value = serde_json::from_str(extras[0].as_deref().expect("extra")).expect("json");
    assert_eq!(extra, json!({"keep": 1, "other": 2}));
}

#[tokio::test]
async fn credentials_reach_no_log_error_audit_row_or_change_event() {
    let h = Harness::open(true).await;
    let mut feed = h.store.change_feed().subscribe();
    let (logs, guard) = capture_trace_logs();
    tracing::trace!("capture-marker-537");
    let now = now_ms();
    let ok = h
        .post(FULL, &json!([record(120, now - 60_000), record(121, now)]))
        .await;
    assert_eq!(ok.status, StatusCode::OK);
    let mut bad = record(122, now - 120_000);
    bad["sgv"] = json!("not a number");
    let failed = h
        .post(FULL, &json!([record(123, now - 180_000), bad]))
        .await;
    assert_eq!(failed.status, StatusCode::BAD_REQUEST);
    drop(guard);
    assert!(
        logs.text().contains("capture-marker-537"),
        "the capture saw nothing"
    );

    let error = failed.body.to_string();
    assert!(!error.contains(TOKEN) && !error.contains(SECRET), "{error}");
    let text = logs.text();
    assert!(!text.contains(TOKEN) && !text.contains(SECRET), "{text}");
    assert_eq!(h.canary_hits("audit_log").await, 0);
    let mut events = 0;
    while let Ok(batch) = feed.try_recv() {
        let debug = format!("{batch:?}");
        assert!(!debug.contains(TOKEN) && !debug.contains(SECRET), "{debug}");
        events += batch.len();
    }
    assert_eq!(events, 2);
}
