//! The POST answer renderer: every field, `null` and absent, the source precedence, `extra`.

use serde_json::{Map, Value, json};
use t1scout_core::id::CoreId;
use t1scout_core::time::{DocInstant, EpochMillis};

use super::doc::{V1EntryDoc, WrittenEntry};
use super::render::from_written;
use super::v1::prepare_v1_entries_sync;
use crate::pipeline::extra::{EXTRA_LIMITS, Extra, ExtraBudget};

/// 2026-01-15T08:00:00.000Z.
const T: i64 = 1_768_464_000_000;
const NS_ID: &str = "e10000001200000000000a01";

fn one(body: Value) -> V1EntryDoc {
    let now = DocInstant::new(T + 60_000).expect("now");
    let mut docs =
        prepare_v1_entries_sync(body.to_string().as_bytes(), now).expect("body prepares");
    assert_eq!(docs.len(), 1);
    docs.remove(0)
}

fn written(doc: V1EntryDoc, created: bool) -> WrittenEntry {
    WrittenEntry {
        doc,
        row: CoreId::from_bytes([7; 16]),
        ns_id: NS_ID.to_owned(),
        created,
        modified_at: EpochMillis::new(T + 5_000),
        server_created_at: created.then_some(EpochMillis::new(T + 5_000)),
    }
}

/// Every modelled field set to a distinct value. `type` is a text whose kind is `other` and `direction` is outside
/// the enum, so the sent text must win; `dateString` carries an offset, so the answer must be the UTC form.
#[test]
fn render_maps_every_column() {
    let doc = one(json!([{
        "type": "Sensor",
        "identifier": "synthetic-identifier",
        "sgv": 104,
        "mbg": 105.5,
        "direction": "Sideways",
        "trend": 4,
        "trendRate": -0.5,
        "delta": 2.25,
        "noise": 1,
        "filtered": 200_000,
        "unfiltered": 210_000.5,
        "rssi": -60,
        "device": "synthetic-cgm",
        "slope": 800,
        "intercept": 30_000,
        "scale": 1.5,
        "isCalibration": true,
        "id": "synthetic-client-id",
        "app": "synthetic-app",
        "subject": "synthetic-subject",
        "modifiedBy": "synthetic-editor",
        "isReadOnly": false,
        "readOnly": true,
        "readonly": false,
        "isValid": true,
        "date": T,
        "dateString": "2026-01-15T10:00:00.000+02:00",
        "mills": T,
        "custom": {"a": 1}
    }]));
    assert_eq!(
        from_written(&written(doc, true)),
        json!({
            "type": "Sensor",
            "identifier": "synthetic-identifier",
            "sgv": 104,
            "mbg": 105.5,
            "direction": "Sideways",
            "trend": 4,
            "trendRate": -0.5,
            "delta": 2.25,
            "noise": 1,
            "filtered": 200_000,
            "unfiltered": 210_000.5,
            "rssi": -60,
            "device": "synthetic-cgm",
            "slope": 800,
            "intercept": 30_000,
            "scale": 1.5,
            "isCalibration": true,
            "id": "synthetic-client-id",
            "app": "synthetic-app",
            "subject": "synthetic-subject",
            "modifiedBy": "synthetic-editor",
            "isReadOnly": false,
            "readOnly": true,
            "readonly": false,
            "isValid": true,
            "date": T,
            "dateString": "2026-01-15T08:00:00.000Z",
            "utcOffset": 120,
            "sysTime": "2026-01-15T08:00:00.000Z",
            "srvModified": T + 5_000,
            "_id": NS_ID,
            "srvCreated": T + 5_000,
            "mills": T,
            "custom": {"a": 1}
        })
    );
}

#[test]
fn integral_numbers_render_without_a_fraction() {
    let doc = one(json!([{"type": "sgv", "sgv": 104.0, "delta": -0.0, "date": T}]));
    let text = from_written(&written(doc, true)).to_string();
    assert!(text.contains(r#""sgv":104,"#), "{text}");
    assert!(text.contains(r#""delta":0,"#), "{text}");
}

#[test]
fn sent_null_stays_null_and_absent_is_omitted() {
    let doc = one(json!([{"type": "sgv", "sgv": null, "date": T}]));
    let got = from_written(&written(doc, true));
    assert_eq!(got.get("sgv"), Some(&Value::Null));
    assert_eq!(got.get("mbg"), None);
    assert_eq!(got.get("dateString"), None);
    assert_eq!(got.get("utcOffset"), Some(&json!(0)));
    assert_eq!(got.get("sysTime"), Some(&json!("2026-01-15T08:00:00.000Z")));
}

#[test]
fn a_merge_answers_no_srv_created() {
    let doc = one(json!([{"type": "sgv", "sgv": 100, "date": T}]));
    let got = from_written(&written(doc, false));
    assert_eq!(got.get("srvCreated"), None);
    assert_eq!(got.get("_id"), Some(&json!(NS_ID)));
}

#[test]
fn extra_never_replaces_a_modelled_key() {
    let mut doc = one(json!([{"type": "sgv", "sgv": 104, "date": T}]));
    let mut extra = Map::new();
    extra.insert("sgv".to_owned(), json!(1));
    extra.insert("_id".to_owned(), json!("other"));
    extra.insert("note".to_owned(), json!("kept"));
    doc.extra = Extra::check(extra, "", &mut ExtraBudget::new(&EXTRA_LIMITS)).expect("extra");
    let got = from_written(&written(doc, true));
    assert_eq!(got.get("sgv"), Some(&json!(104)));
    assert_eq!(got.get("_id"), Some(&json!(NS_ID)));
    assert_eq!(got.get("note"), Some(&json!("kept")));
}
