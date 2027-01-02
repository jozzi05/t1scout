//! v1 treatments body conversion tests. Each test is one state.

use axum::body::Bytes;
use bson::oid::ObjectId;
use serde_json::json;
use t1scout_core::glucose::{Glucose, GlucoseTargets, GlucoseUnit};
use t1scout_core::number::FiniteF64;
use t1scout_core::text::BoundedText;
use t1scout_core::time::{DocInstant, EpochMillis, UtcOffsetMinutes};

use super::super::doc::{Dedup, V1TreatmentDoc};
use super::{
    PrepareV1TreatmentsError, prepare_v1_treatment_put, prepare_v1_treatment_put_sync,
    prepare_v1_treatments_post, prepare_v1_treatments_post_sync,
};
use crate::cast::CastError;
use crate::doc::Sent;
use crate::ids::parse_object_id;
use crate::pipeline::caps::CapError;
use crate::pipeline::error::{FieldPath, PipelineError, Reason};
use crate::pipeline::extra::{EXTRA_LIMITS, Extra, ExtraBudget};
use crate::pipeline::field::V1WriteCtx;

/// 2026-01-15T08:00:00.000Z.
const T: i64 = 1_768_464_000_000;
const HEX: &str = "65a4f0000000000000000001";
const UUID: &str = "550e8400-e29b-41d4-a716-446655440000";

fn now() -> DocInstant {
    DocInstant::new(T + 1000).expect("now in range")
}

fn at(ms: i64) -> DocInstant {
    DocInstant::new(ms).expect("instant in range")
}

fn txt<const MAX: usize>(s: &str) -> BoundedText<MAX> {
    BoundedText::new(s.to_owned()).expect("short text")
}

fn num(x: f64) -> FiniteF64 {
    FiniteF64::try_from(x).expect("finite")
}

fn oid(hex: &str) -> ObjectId {
    parse_object_id(hex).expect("hex object id")
}

fn extra(value: serde_json::Value) -> Extra {
    let serde_json::Value::Object(map) = value else {
        panic!("not an object")
    };
    Extra::check(map, "", &mut ExtraBudget::new(&EXTRA_LIMITS)).expect("within caps")
}

fn empty_extra() -> Extra {
    extra(json!({}))
}

fn ctx() -> V1WriteCtx {
    V1WriteCtx {
        now: now(),
        site_units: Some(GlucoseUnit::MgDl),
    }
}

fn ctx_mmol() -> V1WriteCtx {
    V1WriteCtx {
        now: now(),
        site_units: Some(GlucoseUnit::MmolL),
    }
}

fn blank() -> V1TreatmentDoc {
    V1TreatmentDoc {
        dedup: Dedup::Standard,
        id: None,
        identifier: Sent::Absent,
        created_at: now(),
        utc_offset: Some(UtcOffsetMinutes::UTC),
        event_type: Sent::Absent,
        carbs: None,
        insulin: None,
        percent: None,
        relative: None,
        duration: None,
        absolute: None,
        glucose: None,
        targets: None,
        pre_bolus: None,
        notes: None,
        fat: Sent::Absent,
        protein: Sent::Absent,
        rate: Sent::Absent,
        entered_by: Sent::Absent,
        glucose_type: Sent::Absent,
        units: Sent::Absent,
        profile: Sent::Absent,
        sync_identifier: Sent::Absent,
        client_id: Sent::Absent,
        uuid: Sent::Absent,
        nsclient_id: Sent::Absent,
        pump_id: Sent::Absent,
        pump_serial: Sent::Absent,
        pump_type: Sent::Absent,
        profile_plugin: Sent::Absent,
        date: Sent::Absent,
        is_announcement: Sent::Absent,
        app: Sent::Absent,
        subject: Sent::Absent,
        modified_by: Sent::Absent,
        is_read_only: Sent::Absent,
        read_only: Sent::Absent,
        readonly: Sent::Absent,
        is_valid: Sent::Absent,
        extra: empty_extra(),
    }
}

fn dated() -> V1TreatmentDoc {
    V1TreatmentDoc {
        created_at: at(T),
        ..blank()
    }
}

fn post(body: &str) -> Result<Vec<V1TreatmentDoc>, PrepareV1TreatmentsError> {
    prepare_v1_treatments_post_sync(body.as_bytes(), ctx())
}

fn post_mmol(body: &str) -> Result<Vec<V1TreatmentDoc>, PrepareV1TreatmentsError> {
    prepare_v1_treatments_post_sync(body.as_bytes(), ctx_mmol())
}

fn put(body: &str) -> Result<V1TreatmentDoc, PrepareV1TreatmentsError> {
    prepare_v1_treatment_put_sync(body.as_bytes(), ctx())
}

fn post_ok(body: &str) -> Vec<V1TreatmentDoc> {
    post(body).expect("post")
}

fn one(body: &str) -> V1TreatmentDoc {
    let docs = post_ok(body);
    assert_eq!(docs.len(), 1);
    docs.into_iter().next().expect("one document")
}

fn post_err(body: &str) -> PrepareV1TreatmentsError {
    post(body).expect_err("post should fail")
}

fn pipeline(err: PrepareV1TreatmentsError) -> PipelineError {
    match err {
        PrepareV1TreatmentsError::Pipeline(err) => err,
        other => panic!("expected Pipeline, got {other:?}"),
    }
}

fn v1_json(err: &PipelineError) -> String {
    let (_, body) = err.v1_body();
    serde_json::to_string(&body).expect("v1 body")
}

fn assert_field(err: &PipelineError, path: &str, display: &str, sent: &str) {
    let PipelineError::Field {
        path: FieldPath::At(got),
        ..
    } = err
    else {
        panic!("expected field error, got {err:?}");
    };
    assert_eq!(got, path);
    assert_eq!(err.to_string(), display);
    if sent.chars().filter(|c| !c.is_whitespace()).count() >= 3 {
        assert!(!err.to_string().contains(sent), "{err} contains {sent}");
        let body = v1_json(err);
        assert!(!body.contains(sent), "{body} contains {sent}");
    }
}

fn nested_objects(n: usize, leaf: &str) -> String {
    format!("{}{leaf}{}", "{\"a\":".repeat(n - 1), "}".repeat(n - 1))
}

fn glucose_mgdl(value: f64) -> Glucose {
    Glucose::new(num(value), GlucoseUnit::MgDl).expect("glucose")
}

fn glucose_mmol(value: f64) -> Glucose {
    Glucose::new(num(value), GlucoseUnit::MmolL).expect("glucose")
}

fn targets_mgdl(top: Option<f64>, bottom: Option<f64>) -> GlucoseTargets {
    GlucoseTargets::new(GlucoseUnit::MgDl, top.map(num), bottom.map(num)).expect("targets")
}

fn companion(created: i64) -> V1TreatmentDoc {
    V1TreatmentDoc {
        dedup: Dedup::PreBolusCompanion,
        created_at: at(created),
        utc_offset: None,
        extra: empty_extra(),
        ..blank()
    }
}

// --- POST shape ---

#[test]
fn v1_treatments_020_object_and_array() {
    let object = one(&format!(
        r#"{{"created_at":{T},"eventType":"Meal Bolus","carbs":30}}"#
    ));
    assert_eq!(
        object,
        V1TreatmentDoc {
            event_type: Sent::Value(txt("Meal Bolus")),
            carbs: Some(num(30.0)),
            ..dated()
        }
    );
    let array = post_ok(&format!(
        r#"[{{"created_at":{T},"eventType":"Meal Bolus","carbs":30}}]"#
    ));
    assert_eq!(array.len(), 1);
    assert_eq!(
        array[0],
        V1TreatmentDoc {
            event_type: Sent::Value(txt("Meal Bolus")),
            carbs: Some(num(30.0)),
            ..dated()
        }
    );
}

#[test]
fn v1_treatments_020_empty_array() {
    assert_eq!(post_ok("[]"), Vec::<V1TreatmentDoc>::new());
}

#[test]
fn v1_treatments_020_empty_body_is_now() {
    let docs = prepare_v1_treatments_post_sync(b"", ctx()).expect("empty body");
    assert_eq!(docs, vec![blank()]);
}

#[test]
fn v1_treatments_020_array_element_not_object() {
    let err = pipeline(post_err("[1]"));
    assert_field(&err, "[0]", "bad value in field [0]: invalid value", "1");
}

#[test]
fn v1_treatments_020_array_element_null() {
    let err = pipeline(post_err("[null]"));
    assert_eq!(err.to_string(), "bad value in field [0]: invalid value");
    assert_field(&err, "[0]", "bad value in field [0]: invalid value", "null");
}

#[test]
fn v1_treatments_020_array_element_nested_array() {
    let err = pipeline(post_err("[[]]"));
    assert_field(&err, "[0]", "bad value in field [0]: invalid value", "[]");
}

// --- created_at ---

#[test]
fn v1_treatments_021_missing_created_at_is_now() {
    assert_eq!(one(r#"{"eventType":"Note"}"#).created_at, now());
    assert_eq!(
        one(r#"{"eventType":"Note"}"#),
        V1TreatmentDoc {
            event_type: Sent::Value(txt("Note")),
            ..blank()
        }
    );
}

#[test]
fn v1_treatments_021_unparsable_created_at_is_400() {
    let err = pipeline(post_err(r#"{"created_at":"not-a-date"}"#));
    assert_field(
        &err,
        "created_at",
        "bad value in field created_at: expected a date",
        "not-a-date",
    );
}

#[test]
fn v1_treatments_021_falsy_created_at_is_now() {
    assert_eq!(one(r#"{"created_at":0}"#), blank());
}

#[test]
fn v1_treatments_021_created_at_false_is_now() {
    assert_eq!(one(r#"{"created_at":false}"#), blank());
}

#[test]
fn v1_treatments_021_created_at_true_is_400() {
    let err = pipeline(post_err(r#"{"created_at":true}"#));
    assert_field(
        &err,
        "created_at",
        "bad value in field created_at: expected a date",
        "true",
    );
}

#[test]
fn v1_treatments_021_created_at_numeric_string_is_epoch_ms() {
    assert_eq!(one(r#"{"created_at":"1768464000000"}"#), dated());
}

#[test]
fn v1_treatments_021_created_at_numeric_string_below_2000_is_400() {
    let err = pipeline(post_err(r#"{"created_at":"946684799999"}"#));
    assert_field(
        &err,
        "created_at",
        "bad value in field created_at: expected a date",
        "946684799999",
    );
}

#[test]
fn v1_treatments_021_created_at_fraction_is_instant_zero() {
    let got = one(r#"{"created_at":0.4}"#);
    assert_eq!(got.created_at, at(0));
    assert_eq!(
        got,
        V1TreatmentDoc {
            created_at: at(0),
            ..blank()
        }
    );
}

/// Instant already range-checks; the shared helper answers OutOfRange ("number is out of range").
#[test]
fn v1_treatments_021_created_at_beyond_doc_instant() {
    let err = pipeline(post_err(r#"{"created_at":253402207201000}"#));
    assert_field(
        &err,
        "created_at",
        "bad value in field created_at: number is out of range",
        "253402207201000",
    );
    let PipelineError::Field { reason, .. } = &err else {
        panic!("expected field error, got {err:?}");
    };
    assert_eq!(reason, &Reason::Cast(CastError::OutOfRange));
}

#[test]
fn v1_treatments_022_offset_from_created_at() {
    let got = one(r#"{"created_at":"2026-01-15T10:00:00+02:00"}"#);
    assert_eq!(
        got,
        V1TreatmentDoc {
            utc_offset: Some(UtcOffsetMinutes::new(120).expect("offset")),
            ..dated()
        }
    );
}

#[test]
fn v1_treatments_022_zulu_offset_zero() {
    let got = one(r#"{"created_at":"2026-01-15T08:00:00.000Z"}"#);
    assert_eq!(got, dated());
}

// --- eventTime ---

#[test]
fn v1_treatments_023_event_time_replaces_created_at() {
    let got = one(&format!(
        r#"{{"created_at":"2026-01-15T10:00:00+02:00","eventTime":{}}}"#,
        T + 60_000
    ));
    assert_eq!(
        got,
        V1TreatmentDoc {
            created_at: at(T + 60_000),
            utc_offset: Some(UtcOffsetMinutes::new(120).expect("offset")),
            ..blank()
        }
    );
}

#[test]
fn v1_treatments_023_unparsable_event_time_is_400() {
    let err = pipeline(post_err(&format!(
        r#"{{"created_at":{T},"eventTime":"not-a-date"}}"#
    )));
    assert_field(
        &err,
        "eventTime",
        "bad value in field eventTime: expected a date",
        "not-a-date",
    );
}

#[test]
fn v1_treatments_023_falsy_event_time_ignored() {
    let got = one(&format!(r#"{{"created_at":{T},"eventTime":""}}"#));
    assert_eq!(got, dated());
}

#[test]
fn v1_treatments_023_event_time_number_is_epoch_ms() {
    let got = one(&format!(r#"{{"created_at":{T},"eventTime":{}}}"#, T + 5));
    assert_eq!(
        got,
        V1TreatmentDoc {
            created_at: at(T + 5),
            ..blank()
        }
    );
}

#[test]
fn v1_treatments_023_event_time_with_created_at_missing() {
    let got = one(&format!(r#"{{"eventTime":{T}}}"#));
    assert_eq!(got, dated());
}

#[test]
fn v1_treatments_023_event_time_true_is_400() {
    let err = pipeline(post_err(&format!(
        r#"{{"created_at":{T},"eventTime":true}}"#
    )));
    assert_field(
        &err,
        "eventTime",
        "bad value in field eventTime: expected a date",
        "true",
    );
}

// --- date ---

#[test]
fn date_number_kept() {
    let got = one(&format!(r#"{{"created_at":{T},"date":{T}}}"#));
    assert_eq!(
        got,
        V1TreatmentDoc {
            date: Sent::Value(at(T)),
            ..dated()
        }
    );
}

#[test]
fn date_null_is_null() {
    let got = one(&format!(r#"{{"created_at":{T},"date":null}}"#));
    assert_eq!(
        got,
        V1TreatmentDoc {
            date: Sent::Null,
            ..dated()
        }
    );
}

#[test]
fn date_iso_string_to_ms() {
    let got = one(&format!(
        r#"{{"created_at":{T},"date":"2026-01-15T08:00:00.000Z"}}"#
    ));
    assert_eq!(
        got,
        V1TreatmentDoc {
            date: Sent::Value(at(T)),
            ..dated()
        }
    );
}

#[test]
fn date_unparsable_is_400() {
    let err = pipeline(post_err(&format!(
        r#"{{"created_at":{T},"date":"secret-not-a-date-xyz"}}"#
    )));
    assert_field(
        &err,
        "date",
        "bad value in field date: expected a date",
        "secret-not-a-date-xyz",
    );
}

#[test]
fn date_in_array_path_is_indexed() {
    let err = pipeline(post_err(&format!(
        r#"[{{"created_at":{T}}},{{"created_at":{T},"date":"secret-not-a-date-xyz"}}]"#
    )));
    assert_field(
        &err,
        "[1].date",
        "bad value in field [1].date: expected a date",
        "secret-not-a-date-xyz",
    );
}

#[test]
fn date_empty_string_is_absent() {
    let got = one(&format!(r#"{{"created_at":{T},"date":""}}"#));
    assert_eq!(got, dated());
    assert_eq!(got.date, Sent::Absent);
}

#[test]
fn date_zero_is_absent() {
    let got = one(&format!(r#"{{"created_at":{T},"date":0}}"#));
    assert_eq!(got, dated());
    assert_eq!(got.date, Sent::Absent);
}

#[test]
fn date_false_is_400() {
    let err = pipeline(post_err(&format!(r#"{{"created_at":{T},"date":false}}"#)));
    assert_field(
        &err,
        "date",
        "bad value in field date: expected a date",
        "false",
    );
}

// --- coerce / drops ---

#[test]
fn v1_treatments_024_numeric_strings_cast() {
    let got = one(&format!(
        r#"{{"created_at":{T},"carbs":"20","insulin":"1.5","duration":"30"}}"#
    ));
    assert_eq!(
        got,
        V1TreatmentDoc {
            carbs: Some(num(20.0)),
            insulin: Some(num(1.5)),
            duration: Some(num(30.0)),
            ..dated()
        }
    );
}

#[test]
fn v1_treatments_025_zero_carbs_insulin_dropped() {
    let got = one(&format!(r#"{{"created_at":{T},"carbs":0,"insulin":0}}"#));
    assert_eq!(got, dated());
}

#[test]
fn v1_treatments_025_empty_string_carbs_dropped() {
    let got = one(&format!(r#"{{"created_at":{T},"carbs":""}}"#));
    assert_eq!(got, dated());
}

#[test]
fn v1_treatments_025_duration_zero_kept() {
    let got = one(&format!(r#"{{"created_at":{T},"duration":0}}"#));
    assert_eq!(
        got,
        V1TreatmentDoc {
            duration: Some(num(0.0)),
            ..dated()
        }
    );
}

#[test]
fn v1_treatments_025_duration_null_absent() {
    let got = one(&format!(r#"{{"created_at":{T},"duration":null}}"#));
    assert_eq!(got, dated());
}

#[test]
fn v1_treatments_025_duration_empty_string_is_400() {
    let err = pipeline(post_err(&format!(r#"{{"created_at":{T},"duration":""}}"#)));
    assert_field(
        &err,
        "duration",
        "bad value in field duration: expected a number",
        "\"\"",
    );
}

#[test]
fn v1_treatments_025_absolute_true_is_400() {
    let err = pipeline(post_err(&format!(
        r#"{{"created_at":{T},"absolute":true}}"#
    )));
    assert_field(
        &err,
        "absolute",
        "bad value in field absolute: expected a number",
        "true",
    );
}

#[test]
fn v1_treatments_025_notes_empty_dropped() {
    let got = one(&format!(r#"{{"created_at":{T},"notes":""}}"#));
    assert_eq!(got, dated());
}

#[test]
fn v1_treatments_025_notes_zero_dropped() {
    let got = one(&format!(r#"{{"created_at":{T},"notes":0}}"#));
    assert_eq!(got, dated());
}

#[test]
fn v1_treatments_025_notes_false_dropped() {
    let got = one(&format!(r#"{{"created_at":{T},"notes":false}}"#));
    assert_eq!(got, dated());
}

#[test]
fn v1_treatments_025_notes_number_is_400() {
    let err = pipeline(post_err(&format!(r#"{{"created_at":{T},"notes":5}}"#)));
    assert_field(
        &err,
        "notes",
        "bad value in field notes: expected text",
        "5",
    );
}

#[test]
fn v1_treatments_025_glucose_zero_drops_units_and_type() {
    let got = one(&format!(
        r#"{{"created_at":{T},"glucose":0,"glucoseType":"Finger","units":"mmol"}}"#
    ));
    assert_eq!(got, dated());
}

#[test]
fn v1_treatments_025_glucose_keeps_mmol() {
    let got = one(&format!(
        r#"{{"created_at":{T},"glucose":5.5,"units":"mmol"}}"#
    ));
    assert_eq!(
        got,
        V1TreatmentDoc {
            glucose: Some(glucose_mmol(5.5)),
            units: Sent::Value(txt("mmol")),
            ..dated()
        }
    );
}

#[test]
fn v1_treatments_025_glucose_missing_units_pins_site() {
    let docs = post_mmol(&format!(r#"{{"created_at":{T},"glucose":5.5}}"#)).expect("mmol site");
    assert_eq!(docs.len(), 1);
    assert_eq!(
        docs[0],
        V1TreatmentDoc {
            glucose: Some(glucose_mmol(5.5)),
            ..dated()
        }
    );
}

#[test]
fn v1_treatments_025_glucose_missing_units_mgdl_site() {
    let got = one(&format!(r#"{{"created_at":{T},"glucose":100}}"#));
    assert_eq!(
        got,
        V1TreatmentDoc {
            glucose: Some(glucose_mgdl(100.0)),
            ..dated()
        }
    );
}

#[test]
fn v1_treatments_025_glucose_zero_unknown_units_ok() {
    let got = one(&format!(
        r#"{{"created_at":{T},"glucose":0,"units":"foo"}}"#
    ));
    assert_eq!(got, dated());
}

#[test]
fn v1_treatments_025_glucose_empty_units_pins_site() {
    let got = one(&format!(r#"{{"created_at":{T},"glucose":100,"units":""}}"#));
    assert_eq!(
        got,
        V1TreatmentDoc {
            glucose: Some(glucose_mgdl(100.0)),
            units: Sent::Value(txt("")),
            ..dated()
        }
    );
}

/// KD-92: without site units a kept glucose needs `units`.
fn refused_without_site_units(units: &str) -> PipelineError {
    let body = format!(r#"[{{"created_at":{T}}},{{"created_at":{T},"glucose":5.5{units}}}]"#);
    let ctx = V1WriteCtx {
        now: now(),
        site_units: None,
    };
    pipeline(prepare_v1_treatments_post_sync(body.as_bytes(), ctx).expect_err("no units"))
}

fn assert_missing_units(err: &PipelineError) {
    let PipelineError::Field { path, reason } = err else {
        panic!("expected Field, got {err:?}");
    };
    assert_eq!(path.to_string(), "field [1].units");
    assert!(
        matches!(reason, Reason::Missing { field } if field == "units"),
        "{reason:?}"
    );
}

#[test]
fn glucose_unit_without_site_units_refuses_absent() {
    assert_missing_units(&refused_without_site_units(""));
}

#[test]
fn glucose_unit_without_site_units_refuses_null() {
    assert_missing_units(&refused_without_site_units(r#","units":null"#));
}

#[test]
fn glucose_unit_without_site_units_refuses_empty() {
    assert_missing_units(&refused_without_site_units(r#","units":"""#));
}

#[test]
fn glucose_unit_without_site_units_parses_mmol() {
    let body = format!(r#"{{"created_at":{T},"glucose":5.5,"units":"mmol"}}"#);
    let ctx = V1WriteCtx {
        now: now(),
        site_units: None,
    };
    let docs = prepare_v1_treatments_post_sync(body.as_bytes(), ctx).expect("units sent");
    assert_eq!(docs[0].glucose, Some(glucose_mmol(5.5)));
}

#[test]
fn v1_treatments_025_glucose_mmol_l_uppercase() {
    let got = one(&format!(
        r#"{{"created_at":{T},"glucose":5.5,"units":"MMOL/L"}}"#
    ));
    assert_eq!(
        got,
        V1TreatmentDoc {
            glucose: Some(glucose_mmol(5.5)),
            units: Sent::Value(txt("MMOL/L")),
            ..dated()
        }
    );
}

#[test]
fn v1_treatments_025_glucose_out_of_range_is_400() {
    let err = pipeline(post_err(&format!(
        r#"{{"created_at":{T},"glucose":1e308}}"#
    )));
    assert_field(
        &err,
        "glucose",
        "bad value in field glucose: glucose value is out of range",
        "1e308",
    );
}

// --- Announcement / _id / 030 ---

#[test]
fn v1_treatments_026_announcement_sets_flag() {
    let got = one(&format!(
        r#"{{"created_at":{T},"eventType":"Announcement"}}"#
    ));
    assert_eq!(
        got,
        V1TreatmentDoc {
            event_type: Sent::Value(txt("Announcement")),
            is_announcement: Sent::Value(true),
            ..dated()
        }
    );
}

#[test]
fn v1_treatments_026_announcement_overrides_false() {
    let got = one(&format!(
        r#"{{"created_at":{T},"eventType":"Announcement","isAnnouncement":false}}"#
    ));
    assert_eq!(
        got,
        V1TreatmentDoc {
            event_type: Sent::Value(txt("Announcement")),
            is_announcement: Sent::Value(true),
            ..dated()
        }
    );
}

#[test]
fn v1_treatments_029_hex_id() {
    let got = one(&format!(r#"{{"created_at":{T},"_id":"{HEX}"}}"#));
    assert_eq!(
        got,
        V1TreatmentDoc {
            id: Some(oid(HEX)),
            ..dated()
        }
    );
}

#[test]
fn v1_treatments_029_uuid_id_becomes_identifier() {
    let got = one(&format!(r#"{{"created_at":{T},"_id":"{UUID}"}}"#));
    assert_eq!(
        got,
        V1TreatmentDoc {
            identifier: Sent::Value(txt(UUID)),
            ..dated()
        }
    );
}

#[test]
fn v1_treatments_029_uuid_keeps_existing_identifier() {
    let got = one(&format!(
        r#"{{"created_at":{T},"_id":"{UUID}","identifier":"kept"}}"#
    ));
    assert_eq!(
        got,
        V1TreatmentDoc {
            identifier: Sent::Value(txt("kept")),
            ..dated()
        }
    );
}

#[test]
fn v1_treatments_030_event_type_number_is_500() {
    let err = post_err(r#"{"eventType":1}"#);
    match err {
        PrepareV1TreatmentsError::DedupFieldType {
            field: "eventType",
            doc: None,
        } => {}
        other => panic!("expected DedupFieldType, got {other:?}"),
    }
}

#[test]
fn v1_treatments_030_identifier_object_is_500() {
    let err = post_err(r#"{"identifier":{}}"#);
    match err {
        PrepareV1TreatmentsError::DedupFieldType {
            field: "identifier",
            doc: None,
        } => {}
        other => panic!("expected DedupFieldType, got {other:?}"),
    }
}

#[test]
fn v1_treatments_030_identifier_number_is_500() {
    let err = post_err(r#"{"identifier":5}"#);
    match err {
        PrepareV1TreatmentsError::DedupFieldType {
            field: "identifier",
            doc: None,
        } => {}
        other => panic!("expected DedupFieldType 500, never 400, got {other:?}"),
    }
}

#[test]
fn v1_treatments_030_event_type_null_ok() {
    let got = one(&format!(r#"{{"created_at":{T},"eventType":null}}"#));
    assert_eq!(
        got,
        V1TreatmentDoc {
            event_type: Sent::Null,
            ..dated()
        }
    );
}

#[test]
fn v1_treatments_030_event_type_missing_ok() {
    assert_eq!(one(&format!(r#"{{"created_at":{T}}}"#)), dated());
}

/// Caps and sanitise run on every document, then 030 on every document, then conversion. A later 030
/// therefore wins over an earlier conversion 400.
#[test]
fn v1_treatments_030_precedes_earlier_400() {
    let err = post_err(r#"[{"carbs":"abc"},{"eventType":1}]"#);
    match err {
        PrepareV1TreatmentsError::DedupFieldType {
            field: "eventType",
            doc: Some(1),
        } => {}
        other => panic!("expected DedupFieldType doc 1, got {other:?}"),
    }
}

// --- targets ---

#[test]
fn v1_treatments_034_targets_pinned_mgdl() {
    let docs = post_mmol(&format!(
        r#"{{"created_at":{T},"eventType":"Temporary Target","targetTop":99,"targetBottom":99}}"#
    ))
    .expect("mmol site");
    assert_eq!(docs.len(), 1);
    assert_eq!(
        docs[0],
        V1TreatmentDoc {
            event_type: Sent::Value(txt("Temporary Target")),
            targets: Some(targets_mgdl(Some(99.0), Some(99.0))),
            ..dated()
        }
    );
    assert_eq!(docs[0].targets.expect("targets").unit(), GlucoseUnit::MgDl);
}

#[test]
fn v1_treatments_034_targets_ignore_document_units() {
    let got = one(&format!(
        r#"{{"created_at":{T},"targetTop":99,"units":"mmol"}}"#
    ));
    assert_eq!(
        got,
        V1TreatmentDoc {
            targets: Some(targets_mgdl(Some(99.0), None)),
            ..dated()
        }
    );
}

#[test]
fn v1_treatments_034_target_bottom_zero_keeps_top() {
    let got = one(&format!(
        r#"{{"created_at":{T},"targetTop":99,"targetBottom":0}}"#
    ));
    assert_eq!(
        got,
        V1TreatmentDoc {
            targets: Some(targets_mgdl(Some(99.0), None)),
            ..dated()
        }
    );
}

#[test]
fn v1_treatments_034_target_top_numeric_string() {
    let got = one(&format!(r#"{{"created_at":{T},"targetTop":"99"}}"#));
    assert_eq!(
        got,
        V1TreatmentDoc {
            targets: Some(targets_mgdl(Some(99.0), None)),
            ..dated()
        }
    );
}

#[test]
fn v1_treatments_034_target_bottom_out_of_range_names_bottom() {
    let err = pipeline(post_err(&format!(
        r#"{{"created_at":{T},"targetTop":99,"targetBottom":1e308}}"#
    )));
    assert_field(
        &err,
        "targetBottom",
        "bad value in field targetBottom: glucose value is out of range",
        "1e308",
    );
}

// --- caps / hostile ---

#[test]
fn too_many_treatments_10001() {
    let body = format!("[{}]", vec!["{}"; 10_001].join(","));
    let err = pipeline(post_err(&body));
    assert_eq!(err, PipelineError::TooManyDocuments { what: "treatments" });
    let (_, body) = err.v1_body();
    let text = serde_json::to_string(&body).expect("json");
    assert_eq!(
        text,
        r#"{"status":400,"message":"Too many treatments","description":"Maximum records per request: 10000"}"#
    );
}

#[test]
fn exactly_10000_treatments() {
    let body = format!("[{}]", vec!["{}"; 10_000].join(","));
    let docs = post_ok(&body);
    assert_eq!(docs.len(), 10_000);
    assert_eq!(docs[0], blank());
    assert_eq!(docs[9_999], blank());
}

#[test]
fn malformed_json_is_syntax() {
    let err = pipeline(post_err("{"));
    match err {
        PipelineError::Syntax { .. } => {}
        other => panic!("expected Syntax, got {other:?}"),
    }
}

#[test]
fn scalar_body_is_syntax() {
    let err = pipeline(post_err("5"));
    assert_eq!(err, PipelineError::Syntax { line: 1, column: 1 });
}

#[test]
fn client_id_number_is_400() {
    let err = pipeline(post_err(&format!(
        r#"{{"created_at":{T},"syncIdentifier":424242}}"#
    )));
    assert_field(
        &err,
        "syncIdentifier",
        "bad value in field syncIdentifier: expected text",
        "424242",
    );
}

#[test]
fn client_id_nsclient_number_is_400() {
    let err = pipeline(post_err(&format!(
        r#"{{"created_at":{T},"NSCLIENT_ID":99}}"#
    )));
    assert_field(
        &err,
        "NSCLIENT_ID",
        "bad value in field NSCLIENT_ID: expected text",
        "99",
    );
}

#[test]
fn client_id_string_kept() {
    let got = one(&format!(
        r#"{{"created_at":{T},"syncIdentifier":"loop-1"}}"#
    ));
    assert_eq!(
        got,
        V1TreatmentDoc {
            sync_identifier: Sent::Value(txt("loop-1")),
            ..dated()
        }
    );
}

#[test]
fn carbs_uncastable_is_400() {
    let err = pipeline(post_err(&format!(r#"{{"created_at":{T},"carbs":"abc"}}"#)));
    assert_field(
        &err,
        "carbs",
        "bad value in field carbs: expected a number",
        "abc",
    );
}

#[test]
fn carbs_whitespace_is_400() {
    let err = pipeline(post_err(&format!(r#"{{"created_at":{T},"carbs":" "}}"#)));
    assert_field(
        &err,
        "carbs",
        "bad value in field carbs: expected a number",
        " ",
    );
}

#[test]
fn carbs_true_is_400() {
    let err = pipeline(post_err(&format!(r#"{{"created_at":{T},"carbs":true}}"#)));
    assert_field(
        &err,
        "carbs",
        "bad value in field carbs: expected a number",
        "true",
    );
}

#[test]
fn glucose_uncastable_is_400() {
    let err = pipeline(post_err(&format!(
        r#"{{"created_at":{T},"glucose":"abc"}}"#
    )));
    assert_field(
        &err,
        "glucose",
        "bad value in field glucose: expected a number",
        "abc",
    );
}

#[test]
fn pre_bolus_uncastable_is_400() {
    let err = pipeline(post_err(&format!(r#"{{"created_at":{T},"preBolus":"x"}}"#)));
    assert_field(
        &err,
        "preBolus",
        "bad value in field preBolus: expected a number",
        "x",
    );
}

#[test]
fn unknown_units_with_glucose_is_400() {
    let err = pipeline(post_err(&format!(
        r#"{{"created_at":{T},"glucose":100,"units":"foo"}}"#
    )));
    assert_field(
        &err,
        "units",
        "bad value in field units: unknown glucose unit",
        "foo",
    );
}

#[test]
fn depth_33_is_cap() {
    let body = nested_objects(33, "{}");
    let err = pipeline(post_err(&body));
    assert_eq!(
        err,
        PipelineError::Cap {
            doc: None,
            cap: CapError::TooDeep
        }
    );
}

#[test]
fn notes_16385_is_400() {
    let notes = "n".repeat(16_385);
    let err = pipeline(post_err(&format!(
        r#"{{"created_at":{T},"notes":"{notes}"}}"#
    )));
    assert_field(
        &err,
        "notes",
        "bad value in field notes: text is longer than 16384 characters",
        &notes,
    );
}

#[test]
fn unknown_keys_go_to_extra() {
    let got = one(&format!(
        r#"{{"created_at":{T},"carbs":30,"reason":"synthetic"}}"#
    ));
    assert_eq!(
        got,
        V1TreatmentDoc {
            carbs: Some(num(30.0)),
            extra: extra(json!({"reason": "synthetic"})),
            ..dated()
        }
    );
}

#[test]
fn srv_fields_stripped() {
    let got = one(&format!(
        r#"{{"created_at":{T},"srvCreated":"x","srvModified":true,"utcOffset":99,"eventTime":""}}"#
    ));
    assert_eq!(got, dated());
    assert_eq!(got.extra.as_text(), None);
}

#[test]
fn distinctive_bad_value_never_echoed() {
    let err = pipeline(post_err(&format!(
        r#"{{"created_at":{T},"carbs":"secret-carbs-xyz"}}"#
    )));
    assert_field(
        &err,
        "carbs",
        "bad value in field carbs: expected a number",
        "secret-carbs-xyz",
    );
}

#[test]
fn dedup_field_type_display_never_echoes_value() {
    let err = post_err(r#"{"eventType":424242}"#);
    assert_eq!(err.to_string(), "treatment eventType must be a string");
    assert!(!err.to_string().contains("424242"), "{err}");
}

#[tokio::test]
async fn async_post_matches_sync() {
    let body = format!(r#"{{"created_at":{T},"carbs":30}}"#);
    let sync = prepare_v1_treatments_post_sync(body.as_bytes(), ctx()).expect("sync");
    let prepared = prepare_v1_treatments_post(
        Bytes::from(body),
        EpochMillis::new(T + 1000),
        Some(GlucoseUnit::MgDl),
    )
    .await
    .expect("async");
    assert_eq!(prepared, sync);
}

#[tokio::test]
async fn clock_outside_doc_instant() {
    let err = prepare_v1_treatments_post(
        Bytes::from_static(b"{}"),
        EpochMillis::new(i64::MAX),
        Some(GlucoseUnit::MgDl),
    )
    .await
    .expect_err("clock");
    match err {
        PrepareV1TreatmentsError::Clock => {}
        other => panic!("expected Clock, got {other:?}"),
    }
}

// --- POST 031 ---

#[test]
fn v1_treatments_031_pre_bolus_splits_carbs() {
    let docs = post_ok(&format!(
        r#"{{"created_at":{T},"eventType":"Meal Bolus","carbs":30,"insulin":1,"preBolus":15,"notes":"split"}}"#
    ));
    assert_eq!(docs.len(), 2);
    assert_eq!(
        docs[0],
        V1TreatmentDoc {
            event_type: Sent::Value(txt("Meal Bolus")),
            insulin: Some(num(1.0)),
            pre_bolus: Some(num(15.0)),
            notes: Some(txt("split")),
            ..dated()
        }
    );
    assert_eq!(
        docs[1],
        V1TreatmentDoc {
            event_type: Sent::Value(txt("Meal Bolus")),
            carbs: Some(num(30.0)),
            notes: Some(txt("split")),
            ..companion(T + 15 * 60_000)
        }
    );
}

#[test]
fn v1_treatments_031_no_carbs_skips_companion() {
    let got = one(&format!(
        r#"{{"created_at":{T},"eventType":"Meal Bolus","insulin":1,"preBolus":15}}"#
    ));
    assert_eq!(
        got,
        V1TreatmentDoc {
            event_type: Sent::Value(txt("Meal Bolus")),
            insulin: Some(num(1.0)),
            pre_bolus: Some(num(15.0)),
            ..dated()
        }
    );
}

#[test]
fn v1_treatments_031_zero_pre_bolus_no_split() {
    let got = one(&format!(r#"{{"created_at":{T},"carbs":30,"preBolus":0}}"#));
    assert_eq!(
        got,
        V1TreatmentDoc {
            carbs: Some(num(30.0)),
            ..dated()
        }
    );
}

#[test]
fn v1_treatments_031_companion_without_notes() {
    let docs = post_ok(&format!(
        r#"{{"created_at":{T},"eventType":"Meal Bolus","carbs":30,"preBolus":15}}"#
    ));
    assert_eq!(docs.len(), 2);
    assert_eq!(docs[1].notes, None);
    assert_eq!(docs[1].carbs, Some(num(30.0)));
    assert_eq!(docs[1].created_at, at(T + 15 * 60_000));
}

#[test]
fn v1_treatments_031_array_order_parent_then_companion() {
    let docs = post_ok(&format!(
        r#"[{{"created_at":{T},"carbs":10}},{{"created_at":{T},"carbs":30,"preBolus":15}}]"#
    ));
    assert_eq!(docs.len(), 3);
    assert_eq!(docs[0].carbs, Some(num(10.0)));
    assert_eq!(docs[1].carbs, None);
    assert_eq!(docs[1].pre_bolus, Some(num(15.0)));
    assert_eq!(docs[2].dedup, Dedup::PreBolusCompanion);
    assert_eq!(docs[2].carbs, Some(num(30.0)));
}

#[test]
fn v1_treatments_031_fractional_pre_bolus() {
    let docs = post_ok(&format!(
        r#"{{"created_at":{T},"carbs":30,"preBolus":1.5}}"#
    ));
    assert_eq!(docs.len(), 2);
    assert_eq!(docs[1].created_at, at(T + 90_000));
}

#[test]
fn v1_treatments_031_pre_bolus_overflow_is_400() {
    let err = pipeline(post_err(&format!(
        r#"{{"created_at":{T},"carbs":30,"preBolus":1e20}}"#
    )));
    assert_field(
        &err,
        "preBolus",
        "bad value in field preBolus: number is out of range",
        "1e20",
    );
}

#[test]
fn split_output_can_exceed_10000() {
    let item = format!(r#"{{"created_at":{T},"carbs":1,"preBolus":1}}"#);
    let body = format!("[{}]", vec![item; 10_000].join(","));
    let docs = post_ok(&body);
    assert_eq!(docs.len(), 20_000);
    assert_eq!(docs[0].carbs, None);
    assert_eq!(docs[1].dedup, Dedup::PreBolusCompanion);
    assert_eq!(docs[19_999].dedup, Dedup::PreBolusCompanion);
}

#[test]
fn v1_treatments_031_pre_bolus_numeric_string_splits() {
    let docs = post_ok(&format!(
        r#"{{"created_at":{T},"carbs":30,"preBolus":"15"}}"#
    ));
    assert_eq!(docs.len(), 2);
    assert_eq!(docs[0].pre_bolus, Some(num(15.0)));
    assert_eq!(docs[1].created_at, at(T + 15 * 60_000));
}

#[test]
fn v1_treatments_031_negative_pre_bolus_companion_earlier() {
    let docs = post_ok(&format!(
        r#"{{"created_at":{T},"carbs":30,"preBolus":-15}}"#
    ));
    assert_eq!(docs.len(), 2);
    assert_eq!(docs[1].created_at, at(T - 15 * 60_000));
}

#[test]
fn v1_treatments_031_pre_bolus_1e300_is_400() {
    let err = pipeline(post_err(&format!(
        r#"{{"created_at":{T},"carbs":30,"preBolus":1e300}}"#
    )));
    assert_field(
        &err,
        "preBolus",
        "bad value in field preBolus: number is out of range",
        "1e300",
    );
}

#[test]
fn v1_treatments_031_companion_copies_event_type_null() {
    let docs = post_ok(&format!(
        r#"{{"created_at":{T},"eventType":null,"carbs":30,"preBolus":15}}"#
    ));
    assert_eq!(docs.len(), 2);
    assert_eq!(docs[1].event_type, Sent::Null);
}

#[test]
fn v1_treatments_031_companion_copies_event_type_absent() {
    let docs = post_ok(&format!(r#"{{"created_at":{T},"carbs":30,"preBolus":15}}"#));
    assert_eq!(docs.len(), 2);
    assert_eq!(docs[1].event_type, Sent::Absent);
}

#[test]
fn v1_treatments_031_negative_fractional_delta_time_clips_sum() {
    // T + (-0.00001)*60000 = T - 0.6; TimeClip truncates the sum toward zero → T-1.
    let docs = post_ok(&format!(
        r#"{{"created_at":{T},"carbs":30,"preBolus":-0.00001}}"#
    ));
    assert_eq!(docs.len(), 2);
    assert_eq!(docs[1].created_at, at(T - 1));
}

// --- PUT ---

#[test]
fn v1_treatments_040_put_single_object() {
    let got = put(&format!(
        r#"{{"created_at":{T},"eventType":"Meal Bolus","carbs":30}}"#
    ))
    .expect("put");
    assert_eq!(
        got,
        V1TreatmentDoc {
            event_type: Sent::Value(txt("Meal Bolus")),
            carbs: Some(num(30.0)),
            ..dated()
        }
    );
}

#[test]
fn v1_treatments_040_put_array_is_400() {
    let err = put(r#"[{"created_at":1,"secret-put-array":true}]"#).expect_err("array");
    let err = pipeline(err);
    assert_eq!(err.to_string(), "bad value in the document: invalid value");
    assert!(!err.to_string().contains("secret-put-array"), "{err}");
    let body = v1_json(&err);
    assert!(!body.contains("secret-put-array"), "{body}");
}

#[test]
fn v1_treatments_040_put_pre_bolus_keeps_carbs_no_companion() {
    let got = put(&format!(r#"{{"created_at":{T},"carbs":30,"preBolus":15}}"#)).expect("put");
    assert_eq!(
        got,
        V1TreatmentDoc {
            carbs: Some(num(30.0)),
            pre_bolus: Some(num(15.0)),
            ..dated()
        }
    );
}

#[test]
fn v1_treatments_040_put_created_at_zero_is_now() {
    assert_eq!(put(r#"{"created_at":0}"#).expect("put"), blank());
}

#[test]
fn v1_treatments_040_put_created_at_false_is_now() {
    assert_eq!(put(r#"{"created_at":false}"#).expect("put"), blank());
}

#[test]
fn v1_treatments_040_put_event_type_number_is_500() {
    let err = put(r#"{"eventType":1}"#).expect_err("030");
    match err {
        PrepareV1TreatmentsError::DedupFieldType {
            field: "eventType",
            doc: None,
        } => {}
        other => panic!("expected DedupFieldType, got {other:?}"),
    }
}

#[test]
fn v1_treatments_040_put_uuid_id_becomes_identifier() {
    let got = put(&format!(r#"{{"created_at":{T},"_id":"{UUID}"}}"#)).expect("put");
    assert_eq!(
        got,
        V1TreatmentDoc {
            identifier: Sent::Value(txt(UUID)),
            ..dated()
        }
    );
}

#[test]
fn v1_treatments_040_put_scalar_is_syntax() {
    let err = pipeline(put("5").expect_err("scalar"));
    assert_eq!(err, PipelineError::Syntax { line: 1, column: 1 });
}

#[tokio::test]
async fn async_put_matches_sync() {
    let body = format!(r#"{{"created_at":{T},"carbs":30}}"#);
    let sync = prepare_v1_treatment_put_sync(body.as_bytes(), ctx()).expect("sync");
    let prepared = prepare_v1_treatment_put(
        Bytes::from(body),
        EpochMillis::new(T + 1000),
        Some(GlucoseUnit::MgDl),
    )
    .await
    .expect("async");
    assert_eq!(prepared, sync);
}

#[test]
fn treatments_post_sanitises_notes_before_empty_drop() {
    let emptied = one(&format!(
        r#"{{"created_at":{T},"notes":"<script>x</script>"}}"#
    ));
    assert_eq!(emptied.notes, None);
    let kept = one(&format!(r#"{{"created_at":{T},"notes":"<b>x</b>"}}"#));
    assert_eq!(kept.notes, Some(txt("<b>x</b>")));
}

#[test]
fn treatments_put_sanitises_notes() {
    let emptied = put(&format!(
        r#"{{"created_at":{T},"notes":"<script>x</script>"}}"#
    ))
    .expect("put");
    assert_eq!(emptied.notes, None);
    let kept = put(&format!(r#"{{"created_at":{T},"notes":"<b>x</b>"}}"#)).expect("put");
    assert_eq!(kept.notes, Some(txt("<b>x</b>")));
}

#[test]
fn treatments_030_sees_purified_identifier() {
    let got = one(&format!(
        r#"{{"created_at":{T},"identifier":"<script>x</script>"}}"#
    ));
    assert_eq!(got.identifier, Sent::Value(txt("")));
}

#[test]
fn treatments_batch_markup_overflow_beats_earlier_030() {
    let notes = format!("<b>{}", "x".repeat(64 * 1024));
    let body =
        format!(r#"[{{"created_at":{T},"eventType":1}},{{"created_at":{T},"notes":"{notes}"}}]"#);
    assert_eq!(
        pipeline(post_err(&body)),
        PipelineError::Cap {
            doc: Some(1),
            cap: CapError::MarkupTooLong
        }
    );
}
