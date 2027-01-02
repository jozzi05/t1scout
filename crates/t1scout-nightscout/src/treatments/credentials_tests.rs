//! Body credentials inside v1 treatments (KD-97): `token` / `secret` never reach `ns_treatments.extra`, the
//! written echo or a stored read, for every record of a POST and for a PUT; other unknown fields do. Treatments
//! have no route yet, so this runs the pipeline and the store directly. Generated values only.

use std::sync::Arc;

use serde_json::{Value, json};
use t1scout_core::audit::test_audit_context;
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::glucose::GlucoseUnit;
use t1scout_core::id::IdSource;
use t1scout_core::test_db::{self, TestDb};
use t1scout_core::time::{DocInstant, EpochMillis};

use super::v1::{prepare_v1_treatment_put_sync, prepare_v1_treatments_post_sync};
use super::{TreatmentsStore, render};
use crate::ids::NsIdSource;
use crate::pipeline::field::V1WriteCtx;

/// 2026-01-15T08:00:00.000Z.
const T: i64 = 1_768_464_000_000;
const TOKEN: &str = "tok-canary-537";
const SECRET: &str = "sec-canary-537";

fn ctx() -> V1WriteCtx {
    V1WriteCtx {
        now: DocInstant::new(T).expect("now"),
        site_units: GlucoseUnit::MgDl,
    }
}

fn treatment(carbs: i64, minutes: i64) -> Value {
    json!({
        "eventType": "Carb Correction",
        "created_at": crate::doc::iso_utc(T - minutes * 60_000),
        "carbs": carbs,
        "token": TOKEN,
        "secret": SECRET,
        "xDripCustom": {"carbs": carbs}
    })
}

fn assert_clean(text: &str, what: &str) {
    assert!(
        !text.contains(TOKEN) && !text.contains(SECRET),
        "{what}: {text}"
    );
}

async fn open() -> (TestDb, TreatmentsStore) {
    let db = test_db::open().await;
    let store = TreatmentsStore::new(
        db.pool.clone(),
        Clock::fixed(EpochMillis::new(T + 1_000)),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    );
    (db, store)
}

async fn stored_extras(db: &TestDb) -> Vec<String> {
    sqlx::query_scalar("SELECT json(extra) FROM ns_treatments ORDER BY treatment_id")
        .fetch_all(&db.pool)
        .await
        .expect("extras")
}

#[tokio::test]
async fn every_treatment_of_a_post_and_a_put_is_stored_and_read_without_credentials() {
    let (db, store) = open().await;
    let body = json!([treatment(10, 20), treatment(11, 10)]).to_string();
    let mut docs = prepare_v1_treatments_post_sync(body.as_bytes(), ctx()).expect("post");
    docs.push(
        prepare_v1_treatment_put_sync(treatment(12, 5).to_string().as_bytes(), ctx()).expect("put"),
    );
    let written = store
        .write_v1(test_audit_context(), docs)
        .await
        .expect("write");
    assert_eq!(written.len(), 3);
    for doc in &written {
        let echo = render::from_written(doc);
        assert_clean(&echo.to_string(), "echo");
        assert!(echo.get("xDripCustom").is_some(), "{echo}");
    }

    let extras = stored_extras(&db).await;
    assert_eq!(extras.len(), 3);
    for (extra, carbs) in extras.iter().zip([10, 11, 12]) {
        assert_clean(extra, "stored");
        let extra: Value = serde_json::from_str(extra).expect("json");
        assert_eq!(extra["xDripCustom"], json!({"carbs": carbs}));
    }
}

#[tokio::test]
async fn a_treatment_stored_before_the_fix_is_read_without_them() {
    let (db, store) = open().await;
    let body = json!([{"eventType": "Note", "notes": "synthetic"}]).to_string();
    let docs = prepare_v1_treatments_post_sync(body.as_bytes(), ctx()).expect("post");
    let written = store
        .write_v1(test_audit_context(), docs)
        .await
        .expect("write");
    let id = render::from_written(&written[0])["_id"]
        .as_str()
        .expect("_id")
        .to_owned();
    sqlx::query(
        "UPDATE ns_treatments SET extra = jsonb(json_object('token', ?1, 'keep', 1, 'secret', ?2))",
    )
    .bind(TOKEN)
    .bind(SECRET)
    .execute(&db.pool)
    .await
    .expect("pre-fix row");

    let stored = store.get_by_ns_id(&id).await.expect("read");
    let doc = render::from_stored(&stored[0].core, Some(&stored[0].ns));
    assert_clean(&doc.to_string(), "read");
    assert_eq!(doc["keep"], 1);
}
