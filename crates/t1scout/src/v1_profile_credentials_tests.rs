//! Body credentials inside v1 profiles (KD-97): top-level `token` / `secret`, and the same keys at a store's
//! unknown-field level, are never stored or read back; other unknown fields are. Generated values only.

use axum::http::StatusCode;
use serde_json::{Value, json};

use super::{Harness, days_ago, loop_profile, trio_profile};

const TOKEN: &str = "tok-canary-537";
const SECRET: &str = "sec-canary-537";
const READS: [&str; 3] = [
    "/api/v1/profile",
    "/api/v1/profiles",
    "/api/v1/profile/current",
];

/// A Loop profile with credentials next to its data and at its store level, plus an unknown `customFlag`.
fn with_credentials(start: &str) -> Value {
    let mut doc = loop_profile(start);
    doc["token"] = json!(TOKEN);
    doc["secret"] = json!(SECRET);
    doc["customFlag"] = json!({"synthetic": 1});
    doc["store"]["Default"]["token"] = json!(TOKEN);
    doc
}

fn assert_clean(answer: &Value, what: &str) {
    let text = answer.to_string();
    assert!(
        !text.contains(TOKEN) && !text.contains(SECRET),
        "{what}: {text}"
    );
}

impl Harness {
    /// Every stored `extra` of the profile tables as JSON text.
    async fn profile_extras(&self) -> String {
        sqlx::query_scalar(
            "SELECT coalesce(json_group_array(json(extra)), '[]') FROM ( \
             SELECT extra FROM ns_profile UNION ALL SELECT extra FROM ns_profile_store \
             UNION ALL SELECT extra FROM ns_profile_schedule)",
        )
        .fetch_one(self.store.pool())
        .await
        .expect("extras")
    }

    async fn read_all_clean(&self, expect_flag: bool) {
        for uri in READS {
            let read = self.current(uri).await;
            assert_eq!(read.status, StatusCode::OK, "{uri}");
            assert_clean(&read.body, uri);
            let doc = if read.body.is_array() {
                &read.body[0]
            } else {
                &read.body
            };
            assert!(
                doc.get("token").is_none() && doc.get("secret").is_none(),
                "{uri}"
            );
            if expect_flag {
                assert_eq!(doc["customFlag"], json!({"synthetic": 1}), "{uri}: {doc}");
            }
        }
    }
}

#[tokio::test]
async fn every_profile_of_a_post_is_stored_and_read_without_credentials() {
    let h = Harness::open(true).await;
    let body = json!([
        with_credentials(&days_ago(2.0)),
        with_credentials(&days_ago(1.0))
    ]);
    let posted = h.post(&body).await;
    assert_eq!(posted.status, StatusCode::OK, "{}", posted.body);
    assert_clean(&posted.body, "echo");
    assert_eq!(posted.body[1]["customFlag"], json!({"synthetic": 1}));
    assert_eq!(posted.body[1]["loopSettings"]["dosingEnabled"], json!(true));
    let extras = h.profile_extras().await;
    assert!(
        !extras.contains(TOKEN) && !extras.contains(SECRET),
        "{extras}"
    );
    assert_eq!(extras.matches("customFlag").count(), 2, "{extras}");
    h.read_all_clean(true).await;
}

#[tokio::test]
async fn a_put_is_stored_and_read_without_credentials() {
    let h = Harness::open(true).await;
    let posted = h.post(&trio_profile(&days_ago(1.0))).await.body[0].clone();
    let mut body = with_credentials(&days_ago(0.5));
    body["_id"] = posted["_id"].clone();
    let put = h.put(&body).await;
    assert_eq!(put.status, StatusCode::OK, "{}", put.body);
    assert_clean(&put.body, "echo");
    let extras = h.profile_extras().await;
    assert!(
        !extras.contains(TOKEN) && !extras.contains(SECRET),
        "{extras}"
    );
    h.read_all_clean(true).await;
}

#[tokio::test]
async fn a_profile_stored_before_the_fix_is_read_without_them() {
    let h = Harness::open(true).await;
    let mut body = loop_profile(&days_ago(1.0));
    // An unknown item field gives the first basal item its own `ns_profile_schedule` row.
    body["store"]["Default"]["basal"][0]["note"] = json!("synthetic");
    let posted = h.post(&body).await;
    assert_eq!(posted.status, StatusCode::OK);
    sqlx::query(
        "UPDATE ns_profile SET extra = jsonb(json_object('token', ?1, 'customFlag', \
         json_object('synthetic', 1), 'secret', ?2))",
    )
    .bind(TOKEN)
    .bind(SECRET)
    .execute(h.store.pool())
    .await
    .expect("pre-fix row");
    // The store and schedule-item levels render their own extras.
    for table in ["ns_profile_store", "ns_profile_schedule"] {
        let done = sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE {table} SET extra = jsonb(json_object('token', ?1, 'levelFlag', 1, 'secret', ?2))"
        )))
        .bind(TOKEN)
        .bind(SECRET)
        .execute(h.store.pool())
        .await
        .expect("pre-fix level rows");
        assert_eq!(done.rows_affected(), 1, "{table}");
    }
    h.read_all_clean(true).await;
    for uri in READS {
        let read = h.current(uri).await.body;
        let doc = if read.is_array() { &read[0] } else { &read };
        let store = &doc["store"]["Default"];
        assert_eq!(store["levelFlag"], 1, "{uri}: {doc}");
        assert_eq!(store["basal"][0]["levelFlag"], 1, "{uri}: {doc}");
        assert!(store["basal"][0].get("token").is_none(), "{uri}");
    }
}
