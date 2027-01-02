//! Body credentials in the v1 profile pipeline (KD-97): neither a log line nor an error carries them. Runs the
//! pipeline on the test's thread so the thread-local log capture sees it. Generated values only.

use serde_json::json;
use t1scout_core::test_db::capture_trace_logs;
use t1scout_core::time::DocInstant;

use super::super::{prepare, prepare_one};
use super::{NOW, loop_profile};

const TOKEN: &str = "tok-canary-537";
const SECRET: &str = "sec-canary-537";

#[test]
fn the_profile_pipeline_logs_and_errors_carry_no_credentials() {
    let now = DocInstant::new(NOW).expect("now");
    let mut doc = loop_profile();
    doc["token"] = json!(TOKEN);
    doc["secret"] = json!(SECRET);
    doc["store"]["Default"]["secret"] = json!(SECRET);
    let mut bad = doc.clone();
    bad["startDate"] = json!("not a date");

    let (logs, guard) = capture_trace_logs();
    tracing::trace!("capture-marker-537");
    let ok = prepare(
        json!([doc.clone(), doc.clone()]).to_string().as_bytes(),
        now,
    )
    .expect("prepare");
    let put = prepare_one(doc.to_string().as_bytes(), now).expect("prepare PUT");
    let err = prepare(json!([doc, bad]).to_string().as_bytes(), now).expect_err("bad startDate");
    drop(guard);
    assert!(
        logs.text().contains("capture-marker-537"),
        "the capture saw nothing"
    );

    assert_eq!(ok.len(), 2);
    let stored = format!("{ok:?} {put:?}");
    assert!(
        !stored.contains(TOKEN) && !stored.contains(SECRET),
        "{stored}"
    );
    assert!(stored.contains("dosingEnabled"), "{stored}");
    let err = format!("{err} {err:?}");
    assert!(!err.contains(TOKEN) && !err.contains(SECRET), "{err}");
    let text = logs.text();
    assert!(!text.contains(TOKEN) && !text.contains(SECRET), "{text}");
}
