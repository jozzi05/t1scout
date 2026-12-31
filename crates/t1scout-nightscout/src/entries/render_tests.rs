//! The POST answer renderer: every field, `null` and absent, the source precedence, `extra`.

use serde_json::{Map, Value, json};
use t1scout_core::id::CoreId;
use t1scout_core::time::{DocInstant, EpochMillis, UtcOffsetMinutes};

use super::doc::NsEntryRow;
use super::doc::{V1EntryDoc, WrittenEntry};
use super::render::{from_stored, from_written, text_cells};
use super::v1::prepare_v1_entries_sync;
use crate::pipeline::extra::{EXTRA_LIMITS, Extra, ExtraBudget};
use crate::v1::{EntriesTextWriter, TextFormat};
use t1scout_core::entries::{Direction, Entry, EntryKind, EntryValues};
use t1scout_core::number::FiniteF64;
use t1scout_core::text::BoundedText;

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

// ---- stored entries (v1 reads) ----

fn real(x: f64) -> Option<FiniteF64> {
    Some(FiniteF64::try_from(x).expect("finite"))
}

fn short(s: &str) -> Option<BoundedText<1024>> {
    Some(BoundedText::new(s.to_owned()).expect("short"))
}

/// Every core and Nightscout column set to a distinct value (a calibration's fields included).
fn full_row() -> (Entry, NsEntryRow) {
    let core = Entry {
        id: CoreId::from_bytes([7; 16]),
        modified_at: Some(EpochMillis::new(T + 5_000)),
        server_created_at: Some(EpochMillis::new(T + 4_000)),
        deleted_at: None,
        values: EntryValues {
            measured_at: DocInstant::new(T).expect("date"),
            utc_offset: Some(UtcOffsetMinutes::new(120).expect("offset")),
            kind: Some(EntryKind::Other),
            sgv_mgdl: real(104.0),
            mbg_mgdl: real(105.5),
            direction: Some(Direction::Other),
            trend: Some(4),
            trend_rate: real(-0.5),
            delta: real(2.25),
            noise: Some(1),
            raw_filtered: real(200_000.0),
            raw_unfiltered: real(210_000.5),
            rssi: Some(-60),
            device: short("synthetic-cgm"),
            cal_slope: real(800.0),
            cal_intercept: real(30_000.0),
            cal_scale: real(1.5),
            is_calibration: Some(true),
        },
    };
    let ns = NsEntryRow {
        ns_id: NS_ID.to_owned(),
        object_id: true,
        identifier: Some("synthetic-identifier".to_owned()),
        subject: Some("synthetic-subject".to_owned()),
        modified_by: Some("synthetic-editor".to_owned()),
        app: Some("synthetic-app".to_owned()),
        is_read_only: Some(true),
        read_only: Some(false),
        readonly: Some(true),
        client_id: Some("synthetic-client-id".to_owned()),
        type_text: Some("Sensor".to_owned()),
        sys_time_at: Some(EpochMillis::new(T)),
        date_string_at: Some(EpochMillis::new(T)),
        direction_text: Some("Sideways".to_owned()),
        extra: Some(r#"{"mills":1768464000000,"custom":{"a":1}}"#.to_owned()),
    };
    (core, ns)
}

/// `type` is the sent text (kind `other`), `direction` the free text (arrow `other`), `dateString`/`sysTime` the UTC
/// form of the stored instants, numbers integral where they are (`104`, not `104.0`), `extra` merged last.
#[test]
fn render_stored_maps_every_column() {
    let (core, ns) = full_row();
    assert_eq!(
        from_stored(&core, Some(&ns), None),
        json!({
            "_id": NS_ID,
            "identifier": "synthetic-identifier",
            "id": "synthetic-client-id",
            "app": "synthetic-app",
            "subject": "synthetic-subject",
            "modifiedBy": "synthetic-editor",
            "isReadOnly": true,
            "readOnly": false,
            "readonly": true,
            "dateString": "2026-01-15T08:00:00.000Z",
            "sysTime": "2026-01-15T08:00:00.000Z",
            "type": "Sensor",
            "date": T,
            "utcOffset": 120,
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
            "srvModified": T + 5_000,
            "srvCreated": T + 4_000,
            "mills": 1_768_464_000_000_i64,
            "custom": {"a": 1},
        })
    );
}

/// Without the sent texts, the kind and the arrow are answered; NULL columns are omitted.
#[test]
fn render_stored_falls_back_to_kind_and_arrow() {
    let (mut core, mut ns) = full_row();
    core.values.kind = Some(EntryKind::Sgv);
    core.values.direction = Some(Direction::Flat);
    core.values.mbg_mgdl = None;
    ns.type_text = None;
    ns.direction_text = None;
    ns.identifier = None;
    let doc = from_stored(&core, Some(&ns), None);
    assert_eq!(doc["type"], "sgv");
    assert_eq!(doc["direction"], "Flat");
    assert!(doc.get("mbg").is_none(), "{doc}");
    assert!(doc.get("identifier").is_none(), "{doc}");
}

/// `extra` never replaces a modelled key, and a soft-deleted row answers `isValid: false`.
#[test]
fn render_stored_soft_deleted_and_extra_precedence() {
    let (mut core, mut ns) = full_row();
    core.deleted_at = Some(EpochMillis::new(T + 6_000));
    ns.extra = Some(r#"{"sgv":1,"isValid":true}"#.to_owned());
    let doc = from_stored(&core, Some(&ns), None);
    assert_eq!(doc["sgv"], 104);
    assert_eq!(doc["isValid"], false);
}

/// v1-entries-011: the fill types an untyped entry (no type, or `""`), never a typed one.
#[test]
fn render_stored_fill_only_types_untyped_entries() {
    let (mut core, mut ns) = full_row();
    assert_eq!(from_stored(&core, Some(&ns), Some("sgv"))["type"], "Sensor");
    ns.type_text = Some(String::new());
    assert_eq!(from_stored(&core, Some(&ns), Some("sgv"))["type"], "sgv");
    ns.type_text = None;
    core.values.kind = None;
    assert_eq!(from_stored(&core, Some(&ns), Some("mbg"))["type"], "mbg");
    assert!(from_stored(&core, Some(&ns), None).get("type").is_none());
}

/// A core row with no Nightscout companion has no `_id` and no ns fields.
#[test]
fn render_stored_without_companion() {
    let (core, _) = full_row();
    let doc = from_stored(&core, None, None);
    assert!(doc.get("_id").is_none(), "{doc}");
    assert!(doc.get("sysTime").is_none(), "{doc}");
    assert_eq!(doc["type"], "other");
}

/// The text cells are the rendered values: missing → `Missing`, `null` → `Null`, numbers and strings as rendered.
#[test]
fn text_cells_take_the_rendered_values() {
    let doc =
        json!({"dateString": null, "date": T, "direction": "Flat", "device": "synthetic-cgm"});
    let mut writer = EntriesTextWriter::new(TextFormat::Csv);
    writer.push_row(text_cells(&doc));
    assert_eq!(
        String::from_utf8(writer.finish()).expect("utf8"),
        format!("\"\",{T},,\"Flat\",\"synthetic-cgm\"")
    );
}
