//! The stored activity document v1 GET answers. One test reads a row back through `write_v1` + `search_page`; the
//! others render hand-built rows (no I/O).

use std::sync::Arc;

use serde_json::{Value, json};
use t1scout_core::activity::{Activity, ActivityValues};
use t1scout_core::audit::test_audit_context;
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::id::IdSource;
use t1scout_core::number::FiniteF64;
use t1scout_core::query::{DEFAULT_STATEMENT_BUDGET, Filter, PageQuery, Visibility};
use t1scout_core::test_db;
use t1scout_core::text::BoundedText;
use t1scout_core::time::{DocInstant, EpochMillis};

use super::ActivityStore;
use super::doc::{NsActivityRow, V1ActivityDoc};
use super::query::V1_DEFAULT_SORT;
use super::render::from_stored;
use crate::ids::NsIdSource;
use crate::pipeline::extra::{EXTRA_LIMITS, Extra, ExtraBudget};

const T: i64 = 1_768_464_000_000;
const HEX: &str = "65a1b2c3d4e5f60718293a4b";

fn num(x: f64) -> Option<FiniteF64> {
    Some(FiniteF64::try_from(x).expect("finite"))
}

fn txt(s: &str) -> Option<BoundedText<1024>> {
    Some(BoundedText::new(s.to_owned()).expect("short text"))
}

fn instant(ms: i64) -> DocInstant {
    DocInstant::new(ms).expect("instant")
}

fn bare(at: i64) -> Activity {
    Activity {
        id: IdSource::sequence(T as u64, 1).next_id(),
        modified_at: Some(EpochMillis::new(T)),
        server_created_at: Some(EpochMillis::new(T)),
        deleted_at: None,
        values: ActivityValues {
            occurred_at: instant(at),
            kind: None,
            bpm: None,
            steps: None,
            accuracy: None,
            heartrate: None,
            author: None,
        },
    }
}

fn ns(extra: Option<Value>) -> NsActivityRow {
    NsActivityRow {
        ns_id: HEX.to_owned(),
        id_kind: 0,
        extra: extra.map(|v| v.to_string()),
    }
}

fn keys(doc: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = doc
        .as_object()
        .expect("object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    keys
}

/// A row written by `write_v1` and read by `search_page` renders every modelled field under its Nightscout name,
/// numbers without `.0`, and the `extra` keys (`timeStamp`, `class`, `identifier`) as stored.
#[tokio::test]
async fn stored_renders_modelled_fields_and_extra() {
    let db = test_db::open().await;
    let store = ActivityStore::new(
        db.pool.clone(),
        Clock::fixed(EpochMillis::new(T + 1_000)),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    );
    let serde_json::Value::Object(extra) =
        json!({"timeStamp": T, "class": "walking", "identifier": "watch-1"})
    else {
        unreachable!()
    };
    let doc = V1ActivityDoc {
        id: Some(bson::oid::ObjectId::parse_str(HEX).expect("hex")),
        created_at: instant(T),
        kind: txt("hr-bpm"),
        bpm: num(70.0),
        steps: num(1234.0),
        accuracy: num(0.5),
        heartrate: num(71.25),
        author: txt("xdrip"),
        is_valid: None,
        extra: Extra::check(extra, "", &mut ExtraBudget::new(&EXTRA_LIMITS)).expect("caps"),
    };
    store
        .write_v1(test_audit_context(), vec![doc])
        .await
        .expect("write");
    let q = PageQuery {
        filter: Filter::And(vec![]),
        visibility: Visibility::All,
        sort: vec![V1_DEFAULT_SORT],
        limit: 10,
        residual_leading_sort: false,
    };
    let page = store
        .search_page(&q, None, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("page");
    let hit = &page.rows[0];
    assert_eq!(
        from_stored(&hit.core, hit.ns.as_ref()),
        json!({
            "_id": HEX,
            "created_at": "2026-01-15T08:00:00.000Z",
            "type": "hr-bpm",
            "bpm": 70,
            "steps": 1234,
            "accuracy": 0.5,
            "heartrate": 71.25,
            "enteredBy": "xdrip",
            "timeStamp": T,
            "class": "walking",
            "identifier": "watch-1"
        })
    );
    db.close().await;
}

/// KD-77: an instant sent as `+02:00` is stored as the instant and answered in UTC with milliseconds.
#[test]
fn stored_created_at_is_canonical_utc() {
    let sent: jiff::Timestamp = "2026-01-15T10:00:00+02:00".parse().expect("timestamp");
    let doc = from_stored(&bare(sent.as_millisecond()), Some(&ns(None)));
    assert_eq!(doc["created_at"], "2026-01-15T08:00:00.000Z");
}

#[test]
fn deleted_row_has_is_valid_false() {
    let core = Activity {
        deleted_at: Some(EpochMillis::new(T)),
        ..bare(T)
    };
    assert_eq!(from_stored(&core, Some(&ns(None)))["isValid"], false);
}

/// A live row has no `isValid`, and activity never answers `srvModified` / `srvCreated`.
#[test]
fn live_row_has_no_is_valid_key() {
    let doc = from_stored(&bare(T), Some(&ns(None)));
    assert_eq!(keys(&doc), vec!["_id", "created_at"]);
}

#[test]
fn null_columns_are_omitted() {
    let mut core = bare(T);
    core.values.bpm = num(70.0);
    let doc = from_stored(&core, Some(&ns(None)));
    assert_eq!(keys(&doc), vec!["_id", "bpm", "created_at"]);
}

#[test]
fn extra_never_replaces_a_modelled_key() {
    let mut core = bare(T);
    core.values.bpm = num(70.0);
    let doc = from_stored(
        &core,
        Some(&ns(Some(
            json!({"bpm": 999, "_id": "other", "note": "kept"}),
        ))),
    );
    assert_eq!(doc["bpm"], 70);
    assert_eq!(doc["_id"], HEX);
    assert_eq!(doc["note"], "kept");
}

#[test]
fn row_without_ns_companion_has_no_id() {
    let doc = from_stored(&bare(T), None);
    assert_eq!(keys(&doc), vec!["created_at"]);
}

/// KD-97: a row stored before the fix may hold `token` / `secret` in `extra`; the read never shows them.
#[test]
fn stored_credentials_are_not_rendered() {
    let extra = json!({"token": "tok-canary-537", "timeStamp": 5, "secret": "sec-canary-537"});
    let doc = from_stored(&bare(T), Some(&ns(Some(extra))));
    assert!(!doc.to_string().contains("canary-537"), "{doc}");
    assert_eq!(doc["timeStamp"], json!(5));
}
