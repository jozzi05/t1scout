//! The v1 treatment renderer: the stored document of the reads and the written document of POST / PUT.

use std::sync::Arc;

use serde_json::{Value, json};
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::glucose::{Glucose, GlucoseTargets, GlucoseUnit};
use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::number::FiniteF64;
use t1scout_core::test_db;
use t1scout_core::text::BoundedText;
use t1scout_core::time::{DocInstant, EpochMillis, UtcOffsetMinutes};
use t1scout_core::treatments::{Treatment, TreatmentValues};

use super::TreatmentsStore;
use super::doc::{NsTreatmentRow, Rule, V1TreatmentDoc, WrittenTreatment};
use super::query::TREATMENT_FIELDS;
use super::render::{from_stored, from_written};
use super::v1::prepare_v1_treatments_post_sync;
use crate::ids::NsIdSource;
use crate::pipeline::field::V1WriteCtx;

/// 2026-01-15T08:00:00.000Z.
const T: i64 = 1_768_464_000_000;
const ISO_T: &str = "2026-01-15T08:00:00.000Z";
const NS_ID: &str = "69689e800000000000000a01";
const UUID: &str = "A1B2C3D4-0000-4000-8000-000000000001";

fn num(x: f64) -> FiniteF64 {
    FiniteF64::try_from(x).expect("finite")
}

fn txt<const MAX: usize>(s: &str) -> BoundedText<MAX> {
    BoundedText::new(s.to_owned()).expect("short text")
}

fn at(ms: i64) -> DocInstant {
    DocInstant::new(ms).expect("instant in range")
}

fn values() -> TreatmentValues {
    TreatmentValues {
        occurred_at: at(T),
        utc_offset: Some(UtcOffsetMinutes::new(0).expect("offset")),
        event_type: Some(txt("Note")),
        insulin: None,
        carbs: None,
        fat: None,
        protein: None,
        duration_min: None,
        rate: None,
        percent: None,
        absolute: None,
        relative: None,
        notes: None,
        author: Some(txt("synthetic-tester")),
        glucose: None,
        glucose_source: None,
        targets: None,
        profile_name: None,
    }
}

fn core(values: TreatmentValues) -> Treatment {
    Treatment {
        id: CoreId::from_bytes([7; 16]),
        modified_at: Some(EpochMillis::new(T + 5_000)),
        server_created_at: Some(EpochMillis::new(T + 4_000)),
        deleted_at: None,
        values,
    }
}

fn ns_row() -> NsTreatmentRow {
    NsTreatmentRow {
        ns_id: NS_ID.to_owned(),
        id_kind: 0,
        identifier: None,
        subject: None,
        modified_by: None,
        app: None,
        is_read_only: None,
        read_only: None,
        readonly: None,
        sync_identifier: None,
        client_id: None,
        client_uuid: None,
        nsclient_id: None,
        client_ids_numeric: 0,
        pump_id: None,
        pump_serial: None,
        pump_type: None,
        profile_plugin: None,
        is_announcement: None,
        date_at: None,
        units_text: None,
        pre_bolus_min: None,
        extra: None,
    }
}

fn ctx() -> V1WriteCtx {
    V1WriteCtx {
        now: at(T + 60_000),
        site_units: Some(GlucoseUnit::MgDl),
    }
}

fn posted(body: Value) -> Vec<V1TreatmentDoc> {
    prepare_v1_treatments_post_sync(body.to_string().as_bytes(), ctx()).expect("body prepares")
}

fn one(body: Value) -> V1TreatmentDoc {
    let mut docs = posted(body);
    assert_eq!(docs.len(), 1);
    docs.remove(0)
}

fn written(
    doc: V1TreatmentDoc,
    rule: Rule,
    created: bool,
    identifier: Option<&str>,
) -> WrittenTreatment {
    WrittenTreatment {
        doc,
        row: CoreId::from_bytes([7; 16]),
        ns_id: NS_ID.to_owned(),
        rule,
        created,
        identifier: identifier.map(str::to_owned),
        modified_at: EpochMillis::new(T + 5_000),
        server_created_at: Some(EpochMillis::new(T + 4_000)),
    }
}

/// v1-treatments-007: `carbs` and `insulin` are always in a read document, `null` when not stored.
#[test]
fn stored_without_carbs_or_insulin_renders_both_null() {
    assert_eq!(
        from_stored(&core(values()), Some(&ns_row())),
        json!({
            "_id": NS_ID,
            "created_at": ISO_T,
            "utcOffset": 0,
            "eventType": "Note",
            "enteredBy": "synthetic-tester",
            "carbs": null,
            "insulin": null,
            "srvModified": T + 5_000,
            "srvCreated": T + 4_000
        })
    );
}

/// A document written with `carbs: null, insulin: null` reads back `null` for both, where Nightscout answers `0`
/// (`Number(null)`). Written through the v1 pipeline and the store.
#[tokio::test]
async fn stored_null_carbs_renders_null() {
    let db = test_db::open().await;
    let store = TreatmentsStore::new(
        db.pool.clone(),
        Clock::fixed(EpochMillis::new(T + 60_000)),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    );
    let docs = posted(json!({
        "eventType": "Note",
        "created_at": ISO_T,
        "carbs": null,
        "insulin": null,
        "enteredBy": "synthetic-tester"
    }));
    let written = store
        .write_v1(t1scout_core::audit::test_audit_context(), docs)
        .await
        .expect("write");
    let stored = store
        .get_by_ns_id(&written[0].ns_id)
        .await
        .expect("read back");
    assert_eq!(stored.len(), 1);
    let doc = from_stored(&stored[0].core, Some(&stored[0].ns));
    assert_eq!(doc["carbs"], Value::Null);
    assert_eq!(doc["insulin"], Value::Null);
    assert!(doc.get("carbs").is_some() && doc.get("insulin").is_some());
    db.close().await;
}

/// Integral amounts render without a fraction (`20`, not `20.0`).
#[test]
fn stored_with_amounts_renders_numbers_as_json_real() {
    let doc = from_stored(
        &core(TreatmentValues {
            carbs: Some(num(20.0)),
            insulin: Some(num(1.5)),
            duration_min: Some(num(30.0)),
            ..values()
        }),
        Some(&ns_row()),
    );
    let text = doc.to_string();
    assert!(text.contains(r#""carbs":20,"#), "{text}");
    assert!(text.contains(r#""insulin":1.5,"#), "{text}");
    assert!(text.contains(r#""duration":30,"#), "{text}");
}

#[test]
fn stored_soft_deleted_renders_is_valid_false() {
    let deleted = Treatment {
        deleted_at: Some(EpochMillis::new(T + 6_000)),
        ..core(values())
    };
    assert_eq!(
        from_stored(&deleted, Some(&ns_row()))["isValid"],
        Value::Bool(false)
    );
    assert!(
        from_stored(&core(values()), Some(&ns_row()))
            .get("isValid")
            .is_none()
    );
}

/// A core row never written through Nightscout has no `_id` and no Nightscout-only fields.
#[test]
fn stored_without_ns_row_has_no_id() {
    assert_eq!(
        from_stored(&core(values()), None),
        json!({
            "created_at": ISO_T,
            "utcOffset": 0,
            "eventType": "Note",
            "enteredBy": "synthetic-tester",
            "carbs": null,
            "insulin": null,
            "srvModified": T + 5_000,
            "srvCreated": T + 4_000
        })
    );
}

/// A client id imported from a JSON number (its `client_ids_numeric` bit set) renders as that number; a text id
/// without the bit stays text, even when it looks like a number.
#[test]
fn stored_numeric_client_id_renders_as_number() {
    let row = NsTreatmentRow {
        sync_identifier: Some("7".to_owned()),
        client_id: Some("42".to_owned()),
        client_uuid: Some("synthetic-uuid".to_owned()),
        nsclient_id: Some("1768464000000".to_owned()),
        client_ids_numeric: 2 | 8,
        ..ns_row()
    };
    let doc = from_stored(&core(values()), Some(&row));
    assert_eq!(doc["syncIdentifier"], json!("7"));
    assert_eq!(doc["id"], json!(42));
    assert_eq!(doc["uuid"], json!("synthetic-uuid"));
    assert_eq!(doc["NSCLIENT_ID"], json!(1_768_464_000_000_i64));
}

/// `glucose` is the value as sent (no conversion), next to the `units` text as sent.
#[test]
fn stored_glucose_keeps_sent_value_and_units() {
    let doc = from_stored(
        &core(TreatmentValues {
            event_type: Some(txt("BG Check")),
            glucose: Some(Glucose::new(num(5.5), GlucoseUnit::MmolL).expect("glucose")),
            glucose_source: Some(txt("Finger")),
            ..values()
        }),
        Some(&NsTreatmentRow {
            units_text: Some("mmol".to_owned()),
            ..ns_row()
        }),
    );
    assert_eq!(doc["glucose"], json!(5.5));
    assert_eq!(doc["units"], json!("mmol"));
    assert_eq!(doc["glucoseType"], json!("Finger"));
}

/// v1 targets are stored in mg/dL and answered as stored (v1-treatments-034).
#[test]
fn stored_targets_render_mg_dl_as_stored() {
    let doc = from_stored(
        &core(TreatmentValues {
            event_type: Some(txt("Temporary Target")),
            targets: Some(
                GlucoseTargets::new(GlucoseUnit::MgDl, Some(num(99.0)), Some(num(80.0)))
                    .expect("targets"),
            ),
            duration_min: Some(num(60.0)),
            ..values()
        }),
        Some(&ns_row()),
    );
    assert_eq!(doc["targetTop"], json!(99));
    assert_eq!(doc["targetBottom"], json!(80));
    assert_eq!(doc["duration"], json!(60));
}

/// A fully populated, soft-deleted stored row answers every Nightscout allow-list name.
#[test]
fn stored_renders_every_allow_listed_name() {
    let core = Treatment {
        deleted_at: Some(EpochMillis::new(T + 6_000)),
        ..core(TreatmentValues {
            insulin: Some(num(1.5)),
            carbs: Some(num(20.0)),
            fat: Some(num(5.0)),
            protein: Some(num(10.0)),
            duration_min: Some(num(30.0)),
            rate: Some(num(0.5)),
            percent: Some(num(100.0)),
            absolute: Some(num(120.0)),
            relative: Some(num(10.0)),
            notes: Some(txt("synthetic-notes")),
            glucose: Some(Glucose::new(num(5.5), GlucoseUnit::MmolL).expect("glucose")),
            glucose_source: Some(txt("Finger")),
            targets: Some(
                GlucoseTargets::new(GlucoseUnit::MgDl, Some(num(99.0)), Some(num(80.0)))
                    .expect("targets"),
            ),
            profile_name: Some(txt("synthetic-profile")),
            ..values()
        })
    };
    let row = NsTreatmentRow {
        identifier: Some(UUID.to_owned()),
        subject: Some("synthetic-subject".to_owned()),
        modified_by: Some("synthetic-modified".to_owned()),
        app: Some("synthetic-app".to_owned()),
        is_read_only: Some(true),
        read_only: Some(false),
        readonly: Some(true),
        sync_identifier: Some("synthetic-sync".to_owned()),
        client_id: Some("synthetic-client-id".to_owned()),
        client_uuid: Some("synthetic-client-uuid".to_owned()),
        nsclient_id: Some("synthetic-nsclient".to_owned()),
        pump_id: Some(42),
        pump_serial: Some("synthetic-pump-serial".to_owned()),
        pump_type: Some("synthetic-pump-type".to_owned()),
        profile_plugin: Some("synthetic.EveryColPlugin".to_owned()),
        is_announcement: Some(true),
        date_at: Some(EpochMillis::new(T)),
        units_text: Some("mmol".to_owned()),
        pre_bolus_min: Some(7.5),
        ..ns_row()
    };
    let doc = from_stored(&core, Some(&row));
    for name in TREATMENT_FIELDS.names() {
        assert!(doc.get(name).is_some(), "{name}: {doc}");
    }
}

/// `extra` is merged last: its keys never replace a modelled key, not even the forced `null` amounts.
#[test]
fn stored_extra_never_replaces_a_modelled_key() {
    let row = NsTreatmentRow {
        extra: Some(r#"{"eventType":"Other","carbs":99,"_id":"x","custom":{"a":1}}"#.to_owned()),
        ..ns_row()
    };
    let doc = from_stored(&core(values()), Some(&row));
    assert_eq!(doc["eventType"], json!("Note"));
    assert_eq!(doc["carbs"], Value::Null);
    assert_eq!(doc["_id"], json!(NS_ID));
    assert_eq!(doc["custom"], json!({"a": 1}));
}

/// An inserted document answers with its `_id`, `srvModified` and `srvCreated`, and every sent field.
#[test]
fn written_insert_has_id_and_server_stamps() {
    let doc = one(json!({
        "eventType": "Meal Bolus",
        "created_at": ISO_T,
        "carbs": 30,
        "insulin": 2.5,
        "enteredBy": "synthetic-tester",
        "custom": "kept"
    }));
    assert_eq!(
        from_written(&written(doc, Rule::Amounts, true, None)),
        json!({
            "eventType": "Meal Bolus",
            "created_at": ISO_T,
            "utcOffset": 0,
            "carbs": 30,
            "insulin": 2.5,
            "enteredBy": "synthetic-tester",
            "custom": "kept",
            "srvModified": T + 5_000,
            "srvCreated": T + 4_000,
            "_id": NS_ID
        })
    );
}

/// v1-treatments-032: a replace by the fallback rules without an identifier answers with no `_id`.
#[test]
fn written_fallback_replace_without_identifier_has_no_id() {
    for rule in [Rule::ClientIds, Rule::Amounts, Rule::PreBolus] {
        let doc = one(json!({
            "eventType": "Meal Bolus",
            "created_at": ISO_T,
            "carbs": 30,
            "enteredBy": "synthetic-tester"
        }));
        let answer = from_written(&written(doc, rule, false, None));
        assert!(answer.get("_id").is_none(), "{rule:?}: {answer}");
        assert!(answer.get("identifier").is_none(), "{rule:?}: {answer}");
        assert_eq!(answer["srvModified"], json!(T + 5_000), "{rule:?}");
    }
}

/// A replace by `_id` answers with the stored `_id`.
#[test]
fn written_object_id_replace_has_id() {
    let doc = one(json!({
        "eventType": "Note",
        "created_at": ISO_T,
        "enteredBy": "synthetic-tester"
    }));
    let answer = from_written(&written(doc, Rule::ObjectId, false, None));
    assert_eq!(answer["_id"], json!(NS_ID));
}

/// v1-treatments-028 / KD-30: a replace by identifier answers with the `_id` and the identifier carried from the
/// stored row, even when the document didn't send one.
#[test]
fn written_identifier_replace_has_id_and_carried_identifier() {
    let doc = one(json!({
        "eventType": "Note",
        "created_at": ISO_T,
        "enteredBy": "synthetic-tester"
    }));
    let answer = from_written(&written(doc, Rule::Identifier, false, Some(UUID)));
    assert_eq!(answer["_id"], json!(NS_ID));
    assert_eq!(answer["identifier"], json!(UUID));
}

/// v1-treatments-031: the preBolus companion has no `utcOffset` (Nightscout builds it after `prepareData`).
#[test]
fn written_prebolus_companion_has_no_utc_offset() {
    let mut docs = posted(json!({
        "eventType": "Meal Bolus",
        "created_at": ISO_T,
        "carbs": 40,
        "insulin": 1.5,
        "preBolus": 15,
        "enteredBy": "synthetic-tester",
        "notes": "retry"
    }));
    assert_eq!(docs.len(), 2);
    let companion = docs.remove(1);
    assert_eq!(
        from_written(&written(companion, Rule::PreBolus, false, None)),
        json!({
            "created_at": "2026-01-15T08:15:00.000Z",
            "eventType": "Meal Bolus",
            "carbs": 40,
            "notes": "retry",
            "srvModified": T + 5_000,
            "srvCreated": T + 4_000
        })
    );
}

/// Recorded v1-treatments-021: the write answer has no `carbs` / `insulin` when the document had none.
#[test]
fn written_does_not_force_carbs_or_insulin() {
    let doc = one(json!({
        "eventType": "Note",
        "notes": "synthetic created_at",
        "enteredBy": "synthetic-tester"
    }));
    let answer = from_written(&written(doc, Rule::Amounts, true, None));
    assert!(answer.get("carbs").is_none(), "{answer}");
    assert!(answer.get("insulin").is_none(), "{answer}");
}

/// A field the client sent as `null` is answered as `null`; an absent field is omitted.
#[test]
fn written_sent_null_renders_null() {
    let doc = one(json!({
        "eventType": "Note",
        "created_at": ISO_T,
        "fat": null,
        "enteredBy": null,
        "pumpId": null
    }));
    let answer = from_written(&written(doc, Rule::Amounts, true, None));
    assert_eq!(answer["fat"], Value::Null);
    assert_eq!(answer["enteredBy"], Value::Null);
    assert_eq!(answer.get("pumpId"), Some(&Value::Null));
    assert!(answer.get("fat").is_some() && answer.get("protein").is_none());
}

/// A client-sent `identifier: null` with nothing carried is answered as `null`; a carried UUID replaces it.
#[test]
fn written_sent_null_identifier_without_carry_renders_null() {
    let body = json!({
        "eventType": "Note",
        "created_at": ISO_T,
        "identifier": null,
        "enteredBy": "synthetic-tester"
    });
    let without = from_written(&written(one(body.clone()), Rule::Amounts, true, None));
    assert_eq!(without.get("identifier"), Some(&Value::Null));
    let with = from_written(&written(one(body), Rule::Amounts, true, Some(UUID)));
    assert_eq!(with["identifier"], json!(UUID));
}
