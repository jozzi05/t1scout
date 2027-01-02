//! Body credentials inside v1 device statuses (KD-97): top-level `token` / `secret` never reach the stored
//! `original`, the read or a log line; nested keys of that name and other unknown fields stay. Generated values only.

use serde_json::{Value, json};
use t1scout_core::test_db::capture_trace_logs;
use t1scout_core::time::DocInstant;

use super::{Fx, NOW, T, iso, open};
use crate::devicestatus::prepare_v1_devicestatus_post_sync;

const TOKEN: &str = "tok-canary-537";
const SECRET: &str = "sec-canary-537";

fn status(device: &str, at: i64) -> Value {
    json!({
        "device": device,
        "token": TOKEN,
        "created_at": iso(at),
        "secret": SECRET,
        "pump": {"token": "pump-field", "reservoir": 100},
        "xDripCustom": {"n": 1}
    })
}

fn assert_clean(text: &str, what: &str) {
    assert!(
        !text.contains(TOKEN) && !text.contains(SECRET),
        "{what}: {text}"
    );
}

impl Fx {
    async fn originals(&self) -> Vec<String> {
        sqlx::query_scalar("SELECT json(original) FROM ns_devicestatus ORDER BY devicestatus_id")
            .fetch_all(&self.db.pool)
            .await
            .expect("originals")
    }
}

#[tokio::test]
async fn every_status_is_stored_and_read_without_credentials() {
    let fx = open().await;
    fx.seed(vec![
        status("synthetic-a", T - 300_000),
        status("synthetic-b", T),
    ])
    .await;
    let originals = fx.originals().await;
    assert_eq!(originals.len(), 2);
    for original in &originals {
        assert_clean(original, "original");
        let doc: Value = serde_json::from_str(original).expect("json");
        assert_eq!(doc["pump"]["token"], "pump-field");
        assert_eq!(doc["xDripCustom"], json!({"n": 1}));
    }
    let docs = fx.list("").await;
    assert_eq!(docs.as_array().map(Vec::len), Some(2));
    assert_clean(&docs.to_string(), "read");
    for doc in docs.as_array().expect("array") {
        assert_eq!(doc["pump"]["token"], "pump-field");
        assert_eq!(doc["xDripCustom"], json!({"n": 1}));
    }
}

#[tokio::test]
async fn a_status_stored_before_the_fix_is_read_without_them() {
    let fx = open().await;
    fx.seed(vec![json!({"device": "synthetic-a", "created_at": iso(T)})])
        .await;
    sqlx::query(
        "UPDATE ns_devicestatus SET original = jsonb(json_object('device', 'synthetic-a', \
         'token', ?1, 'secret', ?2, 'keep', 1))",
    )
    .bind(TOKEN)
    .bind(SECRET)
    .execute(&fx.db.pool)
    .await
    .expect("pre-fix row");
    let docs = fx.list("").await;
    assert_clean(&docs.to_string(), "read");
    assert_eq!(docs[0]["keep"], 1);
}

#[test]
fn the_pipeline_logs_and_errors_carry_no_credentials() {
    let now = DocInstant::new(NOW).expect("now");
    let (logs, guard) = capture_trace_logs();
    tracing::trace!("capture-marker-537");
    let ok = Value::Array(vec![
        status("synthetic-a", T - 300_000),
        status("synthetic-b", T),
    ]);
    let prepared =
        prepare_v1_devicestatus_post_sync(ok.to_string().as_bytes(), now).expect("prepare");
    let mut bad = status("synthetic-c", T);
    bad["_id"] = json!("not an object id");
    let failing = Value::Array(vec![status("synthetic-d", T), bad]);
    let err = prepare_v1_devicestatus_post_sync(failing.to_string().as_bytes(), now)
        .expect_err("bad _id");
    drop(guard);
    assert!(
        logs.text().contains("capture-marker-537"),
        "the capture saw nothing"
    );
    assert_eq!(prepared.len(), 2);
    assert_clean(&format!("{err} {err:?}"), "error");
    assert_clean(&logs.text(), "logs");
}
