//! Body credentials in the v1 entries pipeline and store write (KD-97): neither a log line nor an error carries
//! them. Runs on the test's thread so the thread-local log capture sees it. Generated values only.

use std::sync::Arc;

use serde_json::{Value, json};
use t1scout_core::audit::test_audit_context;
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::id::IdSource;
use t1scout_core::test_db::{self, capture_trace_logs};
use t1scout_core::time::{DocInstant, EpochMillis};

use super::T;
use crate::entries::{EntriesStore, prepare_v1_entries_sync};
use crate::ids::NsIdSource;

const TOKEN: &str = "tok-canary-537";
const SECRET: &str = "sec-canary-537";

fn record(sgv: i64, date: i64) -> Value {
    json!({"type": "sgv", "sgv": sgv, "date": date, "token": TOKEN, "secret": SECRET, "xDripCustom": sgv})
}

#[tokio::test]
async fn the_entries_pipeline_and_write_log_and_error_no_credentials() {
    let db = test_db::open().await;
    let store = EntriesStore::new(
        db.pool.clone(),
        Clock::fixed(EpochMillis::new(T + 1_000)),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    );
    let now = DocInstant::new(T + 1_000).expect("now");
    let mut bad = record(122, T - 120_000);
    bad["sgv"] = json!("not a number");

    let (logs, guard) = capture_trace_logs();
    tracing::trace!("capture-marker-537");
    let docs = prepare_v1_entries_sync(
        json!([record(120, T - 60_000), record(121, T)])
            .to_string()
            .as_bytes(),
        now,
    )
    .expect("prepare");
    let debug = format!("{docs:?}");
    store
        .write_v1(test_audit_context(), docs)
        .await
        .expect("write");
    // The same record again: the merge path.
    let again = prepare_v1_entries_sync(json!([record(121, T)]).to_string().as_bytes(), now)
        .expect("prepare");
    store
        .write_v1(test_audit_context(), again)
        .await
        .expect("merge");
    let err = prepare_v1_entries_sync(
        json!([record(123, T - 180_000), bad])
            .to_string()
            .as_bytes(),
        now,
    )
    .expect_err("bad sgv");
    drop(guard);
    assert!(
        logs.text().contains("capture-marker-537"),
        "the capture saw nothing"
    );

    assert!(debug.contains("xDripCustom"), "{debug}");
    for (what, text) in [
        ("docs", debug),
        ("error", format!("{err} {err:?}")),
        ("logs", logs.text()),
    ] {
        assert!(
            !text.contains(TOKEN) && !text.contains(SECRET),
            "{what}: {text}"
        );
    }
}
