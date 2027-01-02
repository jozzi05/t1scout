//! Router tests for GET `/api/v1/devicestatus` on the production builder: flag gate, the caller check before the
//! query, and the follower request shapes from docs/api/clients (xDrip+ F4, Nightguard N13, xDrip4iOS X13/X16,
//! Nightscout Reporter R8, pebble watchfaces U3/U6). Statuses are seeded with SQL: the v1 POST is a later route.
#![allow(
    clippy::expect_used,
    reason = "helpers outside #[test] fns; a failed expectation fails the test"
)]

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::http::{Method, StatusCode, header};
use serde_json::{Value, json};
use t1scout_core::audit::test_audit_context;
use t1scout_core::auth::{Permission, PermissionSet};
use t1scout_core::clock::DriftWarner;
use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::time::EpochMillis;
use t1scout_nightscout::legacy::{Flag, Group, Switch};
use tempfile::TempDir;

use crate::auth::{ApiSecretState, CredentialResolver, StubTable, test_mac};
use crate::config::DATABASE_FILE_NAME;
use crate::store::Store;
use crate::v1_entries::tests::{Answer, answer, raw_parts, send, token_with, unauthorized};
use crate::{AppState, ClientIpSource};

const READ: &str = "stub-read";
const PROFILE: &str = "stub-profile";
const JSON_UTF8: &str = "application/json; charset=utf-8";
const T: i64 = 1_768_464_000_000;
const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;

struct Harness {
    _dir: TempDir,
    store: Store,
    state: AppState,
    /// Rows seeded so far: the next core id and ns id.
    seeded: std::cell::Cell<u64>,
}

/// One seeded live status: `recorded_at`, `original`, and the typed values a `find` reads.
#[derive(Default)]
struct Status {
    at: i64,
    original: Value,
    uploader_battery: Option<i64>,
    top_uploader_battery: Option<i64>,
}

impl Harness {
    /// No API secret configured. `served` turns on the `v1` group and `v1.devicestatus.read`.
    async fn open(served: bool) -> Self {
        let dir = TempDir::new().expect("temp dir");
        let store = Store::open(&dir.path().join(DATABASE_FILE_NAME))
            .await
            .expect("store");
        let ids = IdSource::sequence(T as u64, 1);
        let mut tokens = HashMap::new();
        for (name, permissions) in [
            (
                READ,
                PermissionSet::empty().with(Permission::DevicestatusRead),
            ),
            (
                PROFILE,
                PermissionSet::empty().with(Permission::ProfileRead),
            ),
        ] {
            let id: CoreId = token_with(&store, &ids, name, permissions).await;
            tokens.insert(name.to_owned(), id);
        }
        let state = AppState::load(
            store.clone(),
            test_mac(1),
            ApiSecretState::none(),
            Arc::new(DriftWarner::new()),
        )
        .await
        .expect("flags")
        .with_auth(
            CredentialResolver::with_stubs(
                test_mac(1),
                ApiSecretState::none(),
                StubTable::new(tokens, HashMap::new()),
            ),
            None,
        );
        if served {
            for switch in [
                Switch::Group(Group::V1),
                Switch::Flag(Flag::V1DevicestatusRead),
            ] {
                state
                    .legacy_flags()
                    .set(switch, true, test_audit_context(), EpochMillis::new(T))
                    .await
                    .expect("flag");
            }
        }
        Self {
            _dir: dir,
            store,
            state,
            seeded: std::cell::Cell::new(0),
        }
    }

    fn app(&self) -> Router {
        crate::try_router_with(
            self.state.clone(),
            Router::new(),
            ClientIpSource::ConnectInfo,
            crate::legacy_routes,
        )
        .expect("router")
    }

    fn unregistered(&self) -> Router {
        crate::try_router_with(
            self.state.clone(),
            Router::new(),
            ClientIpSource::ConnectInfo,
            Ok,
        )
        .expect("router")
    }

    async fn get(&self, uri: &str) -> Answer {
        answer(send(self.app(), Method::GET, uri, None).await).await
    }

    /// GET `/api/v1/devicestatus?token=<READ>&<query>`.
    async fn list(&self, query: &str) -> Answer {
        self.get(&format!("/api/v1/devicestatus?token={READ}&{query}"))
            .await
    }

    /// Inserts one status the way a v1 write stores it; returns its ns id.
    async fn seed(&self, status: Status) -> String {
        let n = self.seeded.get() + 1;
        self.seeded.set(n);
        let id = format!("{n:016}").into_bytes();
        let ns_id = format!("{n:024x}");
        let pool = self.store.pool();
        sqlx::query(
            "INSERT INTO devicestatus (id, modified_at, server_created_at, deleted_at, recorded_at, utc_offset_min, device)
             VALUES (?1, ?2, ?2, NULL, ?3, 0, 'synthetic-uploader')",
        )
        .bind(&id)
        .bind(T)
        .bind(status.at)
        .execute(pool)
        .await
        .expect("core row");
        sqlx::query(
            "INSERT INTO ns_devicestatus (devicestatus_id, ns_id, id_kind, uploader_battery, original)
             VALUES (?1, ?2, 0, ?3, jsonb(?4))",
        )
        .bind(&id)
        .bind(&ns_id)
        .bind(status.top_uploader_battery)
        .bind(status.original.to_string())
        .execute(pool)
        .await
        .expect("ns row");
        if let Some(battery) = status.uploader_battery {
            sqlx::query("INSERT INTO devicestatus_uploader (parent_id, battery) VALUES (?1, ?2)")
                .bind(&id)
                .bind(battery)
                .execute(pool)
                .await
                .expect("uploader row");
        }
        ns_id
    }

    /// `n` plain statuses five minutes apart, newest one minute ago; `original.device` numbered from the newest.
    async fn seed_recent(&self, n: i64) {
        let now = now_ms();
        for i in 0..n {
            self.seed(Status {
                at: now - MINUTE - i * 5 * MINUTE,
                original: json!({"device": format!("synthetic-{i}")}),
                ..Status::default()
            })
            .await;
        }
    }

    async fn audit_rows(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE subject = 'devicestatus'")
            .fetch_one(self.store.pool())
            .await
            .expect("audit")
    }
}

fn now_ms() -> i64 {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("after 1970");
    i64::try_from(since.as_millis()).expect("ms fit")
}

fn iso(ms: i64) -> String {
    jiff::Timestamp::from_millisecond(ms)
        .expect("in range")
        .to_string()
}

fn devices(a: &Answer) -> Vec<&str> {
    a.body
        .as_array()
        .expect("array")
        .iter()
        .map(|doc| doc["device"].as_str().expect("device"))
        .collect()
}

fn ok_json(a: &Answer) {
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    assert_eq!(a.content_type, JSON_UTF8);
}

// ---- gate and auth ----

#[tokio::test]
async fn read_flag_off_answers_like_an_unknown_route() {
    let h = Harness::open(false).await;
    h.seed_recent(1).await;
    for (method, uri) in [
        (Method::GET, "/api/v1/devicestatus"),
        (Method::GET, "/api/v1/devicestatus.json"),
        (Method::GET, "/api/v1/devicestatus?token=stub-read"),
        (Method::HEAD, "/api/v1/devicestatus"),
    ] {
        let gated = raw_parts(send(h.app(), method.clone(), uri, None).await).await;
        let unknown = raw_parts(send(h.unregistered(), method.clone(), uri, None).await).await;
        assert_eq!(gated, unknown, "{method} {uri}");
    }
}

/// 401 before the `count` refusal; a token without `devicestatus:read` is refused too.
#[tokio::test]
async fn read_needs_devicestatus_read_checked_before_the_query() {
    let h = Harness::open(true).await;
    for uri in [
        "/api/v1/devicestatus?count=-1".to_owned(),
        "/api/v1/devicestatus.json?count=abc".to_owned(),
        format!("/api/v1/devicestatus?token={PROFILE}&count=-1"),
        format!("/api/v1/devicestatus?token={PROFILE}"),
    ] {
        let a = h.get(&uri).await;
        assert_eq!(a.status, StatusCode::UNAUTHORIZED, "{uri}");
        assert_eq!(a.body, unauthorized(), "{uri}");
    }
    let a = h.list("count=-1").await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);
    assert_eq!(a.body["message"], "Bad count");
}

// ---- GET ----

/// xDrip+ follower F4: `GET /api/v1/devicestatus.json?count=1`.
#[tokio::test]
async fn xdrip_f4_count_1_answers_newest_json_array() {
    let h = Harness::open(true).await;
    h.seed_recent(3).await;
    let a = h
        .get(&format!("/api/v1/devicestatus.json?count=1&token={READ}"))
        .await;
    ok_json(&a);
    assert_eq!(devices(&a), ["synthetic-0"]);
    let doc = &a.body[0];
    assert_eq!(doc["_id"], "000000000000000000000001");
    assert_eq!(doc["utcOffset"], 0);
    assert_eq!(doc["srvModified"], T);
    assert!(
        doc["created_at"]
            .as_str()
            .expect("created_at")
            .ends_with('Z')
    );
}

/// xDrip4iOS X13: no suffix, no query (default 10, v1-devicestatus-001).
#[tokio::test]
async fn xdrip4ios_x13_no_suffix_answers_json_default_10() {
    let h = Harness::open(true).await;
    h.seed_recent(12).await;
    let a = h.get(&format!("/api/v1/devicestatus?token={READ}")).await;
    ok_json(&a);
    let expected: Vec<String> = (0..10).map(|i| format!("synthetic-{i}")).collect();
    assert_eq!(devices(&a), expected);
}

/// v1-query-011: every suffix answers JSON.
#[tokio::test]
async fn csv_suffix_answers_json() {
    let h = Harness::open(true).await;
    h.seed_recent(2).await;
    for suffix in ["csv", "tsv", "txt"] {
        let a = h
            .get(&format!("/api/v1/devicestatus.{suffix}?token={READ}"))
            .await;
        ok_json(&a);
        assert_eq!(devices(&a), ["synthetic-0", "synthetic-1"], "{suffix}");
    }
}

/// Nightguard N13 reads `pump.extended` (AAPS fields), kept in `original`.
#[tokio::test]
async fn nightguard_n13_returns_pump_extended_from_original() {
    let h = Harness::open(true).await;
    let pump = json!({"reservoir": 112.5, "extended": {"ActiveProfile": "synthetic", "TempBasalRemaining": 10}});
    h.seed(Status {
        at: now_ms() - MINUTE,
        original: json!({"device": "synthetic-pump", "pump": pump.clone()}),
        ..Status::default()
    })
    .await;
    let a = h.list("count=5").await;
    ok_json(&a);
    assert_eq!(a.body[0]["pump"], pump);
}

/// Nightscout Reporter R8: `$gte` / `$lte` and `count=100000`, more than one page of 100.
#[tokio::test]
async fn reporter_r8_two_sided_count_100000_streams_all() {
    let h = Harness::open(true).await;
    for i in 0..250 {
        h.seed(Status {
            at: T + i * 5 * MINUTE,
            original: json!({"device": format!("synthetic-{i}")}),
            ..Status::default()
        })
        .await;
    }
    h.seed(Status {
        at: T + 10 * DAY,
        original: json!({"device": "synthetic-outside"}),
        ..Status::default()
    })
    .await;
    let a = h
        .list(&format!(
            "find[created_at][$gte]={}&find[created_at][$lte]={}&count=100000",
            iso(T),
            iso(T + DAY)
        ))
        .await;
    ok_json(&a);
    let expected: Vec<String> = (0..250).rev().map(|i| format!("synthetic-{i}")).collect();
    assert_eq!(devices(&a), expected);
}

/// Pebble U3: `find[$or][0][uploaderBattery][$exists]=true&find[$or][1][uploader][$exists]=true`.
#[tokio::test]
async fn pebble_u3_or_exists_matches_either() {
    let h = Harness::open(true).await;
    let now = now_ms();
    for (i, (top, child)) in [(Some(60), None), (None, Some(70)), (None, None)]
        .into_iter()
        .enumerate()
    {
        h.seed(Status {
            at: now - MINUTE * (i as i64 + 1),
            original: json!({"device": format!("synthetic-{i}")}),
            top_uploader_battery: top,
            uploader_battery: child,
        })
        .await;
    }
    let a = h
        .list("find[$or][0][uploaderBattery][$exists]=true&find[$or][1][uploader][$exists]=true&count=5")
        .await;
    ok_json(&a);
    assert_eq!(devices(&a), ["synthetic-0", "synthetic-1"]);
}

/// Pebble U6 `find[loop.failureReason][$not][$exists]=true` is refused, as Nightscout does (D1).
#[tokio::test]
async fn pebble_u6_loop_failure_reason_not_is_400() {
    let h = Harness::open(true).await;
    let a = h
        .list("find[loop.failureReason][$not][$exists]=true&count=1")
        .await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);
    assert_eq!(a.content_type, JSON_UTF8);
    assert_eq!(a.body["status"], 400);
    assert!(
        a.body["message"]
            .as_str()
            .expect("message")
            .starts_with("Query operator $not"),
        "{}",
        a.body
    );
}

/// v1-devicestatus-004: `uploader.battery` compares as an integer.
#[tokio::test]
async fn typed_find_uploader_battery_integer() {
    let h = Harness::open(true).await;
    let now = now_ms();
    for (i, battery) in [15, 87, 9].into_iter().enumerate() {
        h.seed(Status {
            at: now - MINUTE * (i as i64 + 1),
            original: json!({"device": format!("synthetic-{i}"), "uploader": {"battery": battery}}),
            uploader_battery: Some(battery),
            ..Status::default()
        })
        .await;
    }
    let a = h.list("find[uploader.battery][$lt]=20").await;
    ok_json(&a);
    assert_eq!(devices(&a), ["synthetic-0", "synthetic-2"]);
}

/// KD-93: a field kept only in `original` can't be filtered.
#[tokio::test]
async fn find_is_charging_is_400() {
    let h = Harness::open(true).await;
    let a = h.list("find[isCharging]=true").await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);
    assert_eq!(a.body["message"], "unknown or unsupported field");
}

/// v1-query-072: `find[_id]` lifts the 4-day window.
#[tokio::test]
async fn find_id_hex_lists_without_window() {
    let h = Harness::open(true).await;
    let old = h
        .seed(Status {
            at: T,
            original: json!({"device": "synthetic-old"}),
            ..Status::default()
        })
        .await;
    h.seed_recent(1).await;
    assert_eq!(devices(&h.list("").await), ["synthetic-0"]);
    let a = h.list(&format!("find[_id]={}", old.to_uppercase())).await;
    ok_json(&a);
    assert_eq!(devices(&a), ["synthetic-old"]);
    assert_eq!(a.body[0]["_id"], old);
}

#[tokio::test]
async fn sort_created_at_ascending_oldest_first() {
    let h = Harness::open(true).await;
    h.seed_recent(3).await;
    let a = h.list("sort[created_at]=1").await;
    ok_json(&a);
    assert_eq!(devices(&a), ["synthetic-2", "synthetic-1", "synthetic-0"]);
}

/// v1-devicestatus-007: no `Last-Modified`, and `If-Modified-Since` never answers 304.
#[tokio::test]
async fn no_last_modified_header_and_if_modified_since_ignored() {
    let h = Harness::open(true).await;
    h.seed_recent(1).await;
    let request = axum::http::Request::builder()
        .uri(format!("/api/v1/devicestatus?token={READ}"))
        .header(header::IF_MODIFIED_SINCE, "Fri, 01 Jan 2100 00:00:00 GMT")
        .body(axum::body::Body::empty())
        .expect("request");
    let response = tower::ServiceExt::oneshot(h.app(), request)
        .await
        .expect("response");
    assert_eq!(response.status(), StatusCode::OK);
    assert!(response.headers().get(header::LAST_MODIFIED).is_none());
    assert_eq!(devices(&answer(response).await), ["synthetic-0"]);
}

/// v1-query-035: `count=0` with a two-sided `created_at` range reads everything, with the deprecation headers.
#[tokio::test]
async fn count_zero_has_deprecation_headers() {
    let h = Harness::open(true).await;
    h.seed_recent(12).await;
    let now = now_ms();
    let uri = format!(
        "/api/v1/devicestatus?token={READ}&count=0&find[created_at][$gte]={}&find[created_at][$lte]={}",
        iso(now - DAY),
        iso(now)
    );
    let response = send(h.app(), Method::GET, &uri, None).await;
    assert_eq!(response.headers()["deprecation"], "true");
    let warning = response.headers()[header::WARNING].to_str().expect("ascii");
    assert!(warning.contains("API_V1_COUNT_ZERO_WINDOW"), "{warning}");
    assert_eq!(devices(&answer(response).await).len(), 12);
}

#[tokio::test]
async fn get_writes_no_audit_row() {
    let h = Harness::open(true).await;
    h.seed_recent(2).await;
    ok_json(&h.list("count=2").await);
    assert_eq!(h.audit_rows().await, 0);
}
