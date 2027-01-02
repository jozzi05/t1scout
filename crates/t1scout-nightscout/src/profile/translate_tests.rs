//! Nightscout profile translation tests (#129). One behaviour per test. Synthetic ids and payloads only.

use std::collections::HashSet;
use std::sync::Arc;

use serde_json::{Value, json};
use sqlx::SqlitePool;
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::glucose::GlucoseUnit;
use t1scout_core::id::IdSource;
use t1scout_core::profile::Validity;
use t1scout_core::test_db::{self, TestDb};
use t1scout_core::time::{DocInstant, EpochMillis};

use super::document::to_document;
use super::translate::{
    ImportSkipReason, ProfileTranslateError, translate_import, translate_import_batch,
    translate_posted, translate_posted_batch,
};
use super::*;
use crate::cast::CastError;
use crate::ids::NsIdSource;
use crate::pipeline::caps::CapError;
use crate::pipeline::error::{FieldPath, MAX_ERROR_TEXT, PipelineError, Reason, cap_text};
use crate::pipeline::extra::{EXTRA_LIMITS, ExtraError};
use crate::pipeline::field::V1WriteCtx;
use crate::pipeline::sanitise::MarkupBudget;
use crate::v1::V1Error;

const T: i64 = 1_768_464_000_000;
/// Site display units for the posted-path tests; the v1 route passes `None` (KD-91).
const SITE: Option<GlucoseUnit> = Some(GlucoseUnit::MmolL);
const AAAA: &str = "aaaaaaaaaaaaaaaaaaaaaaaa";
const BBBB: &str = "bbbbbbbbbbbbbbbbbbbbbbbb";
const CCCC: &str = "cccccccccccccccccccccccc";
const AAAA_UPPER: &str = "AAAAAAAAAAAAAAAAAAAAAAAA";

fn instant(ms: i64) -> DocInstant {
    DocInstant::new(ms).expect("instant in range")
}

fn ctx() -> V1WriteCtx {
    V1WriteCtx {
        now: instant(T),
        site_units: Some(GlucoseUnit::MmolL),
    }
}

fn ctx_mgdl() -> V1WriteCtx {
    V1WriteCtx {
        now: instant(T),
        site_units: Some(GlucoseUnit::MgDl),
    }
}

fn profile_p() -> Value {
    json!({
        "defaultProfile": "Synthetic",
        "startDate": "2026-01-15T08:00:00.000Z",
        "created_at": "2026-01-15T08:00:00.000Z",
        "units": "mmol",
        "store": {
            "Synthetic": {
                "dia": 5,
                "timezone": "UTC",
                "units": "mmol",
                "basal": [{"time": "00:00", "value": 0.8, "timeAsSeconds": 0}],
                "carbratio": [{"time": "00:00", "value": 10, "timeAsSeconds": 0}],
                "sens": [{"time": "00:00", "value": 2.5, "timeAsSeconds": 0}],
                "target_low": [{"time": "00:00", "value": 5, "timeAsSeconds": 0}],
                "target_high": [{"time": "00:00", "value": 7, "timeAsSeconds": 0}]
            }
        }
    })
}

fn with_basal(item: Value) -> Value {
    let mut doc = profile_p();
    doc["store"]["Synthetic"]["basal"] = json!([item]);
    doc
}

fn posted(doc: Value) -> NsProfileWrite {
    translate_posted(
        doc,
        instant(T),
        SITE,
        None,
        &mut MarkupBudget::per_request(),
    )
    .expect("translate")
}

fn posted_err(doc: Value) -> ProfileTranslateError {
    translate_posted(
        doc,
        instant(T),
        SITE,
        None,
        &mut MarkupBudget::per_request(),
    )
    .expect_err("translate error")
}

fn field_at(err: &ProfileTranslateError) -> &str {
    match err {
        ProfileTranslateError::Pipeline(PipelineError::Field {
            path: FieldPath::At(path),
            ..
        }) => path,
        other => panic!("expected field path, got {other:?}"),
    }
}

fn field_reason(err: &ProfileTranslateError) -> &Reason {
    match err {
        ProfileTranslateError::Pipeline(PipelineError::Field { reason, .. }) => reason,
        other => panic!("expected field, got {other:?}"),
    }
}

fn v1_json(err: &ProfileTranslateError) -> (u16, Value) {
    V1Error::from(err.clone()).status_and_body()
}

fn v1_status_desc(err: &ProfileTranslateError) -> (u16, String) {
    let (status, value) = v1_json(err);
    let desc = value
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    (status, desc)
}

fn basal_seconds(write: &NsProfileWrite) -> u32 {
    write.stores[0].basal[0].0.seconds.get()
}

fn import_id(doc: &mut Value, id: &str) {
    doc["_id"] = json!(id);
}

struct Fx {
    db: TestDb,
    store: NsProfileStore,
    clock: Clock,
}

async fn fx() -> Fx {
    let db = test_db::open().await;
    let clock = Clock::fixed(EpochMillis::new(T));
    let store = NsProfileStore::new(
        db.pool.clone(),
        clock.clone(),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    );
    Fx { db, store, clock }
}

impl Fx {
    fn pool(&self) -> &SqlitePool {
        &self.db.pool
    }

    async fn write(&self, writes: Vec<NsProfileWrite>) -> Vec<NsProfileWritten> {
        self.clock.set(EpochMillis::new(T));
        self.store
            .write(t1scout_core::audit::test_audit_context(), writes)
            .await
            .expect("write")
    }

    async fn close(self) {
        self.db.close().await;
    }
}

async fn last(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT last FROM change_clock")
        .fetch_one(pool)
        .await
        .expect("clock")
}

async fn count(pool: &SqlitePool, table: &'static str) -> i64 {
    let sql = match table {
        "profile" => "SELECT count(*) FROM profile",
        "ns_profile" => "SELECT count(*) FROM ns_profile",
        "ns_profile_store" => "SELECT count(*) FROM ns_profile_store",
        "ns_profile_schedule" => "SELECT count(*) FROM ns_profile_schedule",
        _ => panic!("table"),
    };
    sqlx::query_scalar(sql)
        .fetch_one(pool)
        .await
        .expect("count")
}

async fn load_one(fx: &Fx, id: t1scout_core::id::CoreId) -> NsProfile {
    fx.store
        .get_many(&[id])
        .await
        .expect("get")
        .into_iter()
        .next()
        .expect("row")
}

fn json_eq(got: Option<&str>, expected: Value) {
    let text = got.expect("extra");
    let parsed: Value = serde_json::from_str(text).expect("json");
    assert_eq!(parsed, expected);
}

#[tokio::test]
async fn c8_1_missing_time_as_seconds_from_time() {
    let write = posted(with_basal(json!({"time": "01:00", "value": 0.8})));
    assert_eq!(basal_seconds(&write), 3600);
    let fx = fx().await;
    let written = fx.write(vec![write]).await;
    let stored = load_one(&fx, written[0].id).await;
    assert_eq!(
        stored.core.values.stores[0].schedules.basal[0]
            .seconds
            .get(),
        3600
    );
    fx.close().await;
}

#[test]
fn c8_2_time_wins_over_out_of_range_time_as_seconds() {
    let write = posted(with_basal(
        json!({"time": "00:00", "timeAsSeconds": 86400, "value": 0.8}),
    ));
    assert_eq!(basal_seconds(&write), 0);
}

#[test]
fn c8_3_unusable_time_is_400_on_time() {
    let err = posted_err(with_basal(json!({"time": "nope", "value": 0.8})));
    assert_eq!(field_at(&err), "store.Synthetic.basal[0].time");
    let (status, desc) = v1_status_desc(&err);
    assert_eq!(status, 400);
    assert!(!desc.contains("nope"), "{desc}");
}

#[tokio::test]
async fn c8_4_import_skips_bad_time_and_keeps_the_next() {
    let mut bad = with_basal(json!({"time": "nope", "value": 0.8}));
    import_id(&mut bad, AAAA);
    let mut good = profile_p();
    import_id(&mut good, BBBB);
    let mut seen = HashSet::new();
    let batch = translate_import_batch(vec![bad, good], &ctx(), &mut seen);
    assert_eq!(batch.writes.len(), 1);
    assert_eq!(
        batch.writes[0].write.ns_id.as_ref().map(|id| id.as_str()),
        Some(BBBB)
    );
    assert_eq!(batch.skipped.len(), 1);
    assert!(matches!(
        batch.skipped[0].reason,
        ImportSkipReason::Pipeline(_)
    ));
    let fx = fx().await;
    let writes: Vec<NsProfileWrite> = batch.writes.into_iter().map(|row| row.write).collect();
    fx.write(writes).await;
    assert_eq!(count(fx.pool(), "profile").await, 1);
    fx.close().await;
}

#[test]
fn c8_5_matching_time_wins_over_conflicting_seconds() {
    let write = posted(with_basal(
        json!({"time": "01:00", "timeAsSeconds": 0, "value": 0.8}),
    ));
    assert_eq!(basal_seconds(&write), 3600);
}

#[test]
fn c8_6_time_as_seconds_without_time() {
    let write = posted(with_basal(json!({"timeAsSeconds": 7200, "value": 0.8})));
    assert_eq!(basal_seconds(&write), 7200);
}

#[test]
fn c8_7_twenty_four_hundred_is_400() {
    let err = posted_err(with_basal(json!({"time": "24:00", "value": 0.8})));
    assert_eq!(field_at(&err), "store.Synthetic.basal[0].time");
    let (status, desc) = v1_status_desc(&err);
    assert_eq!(status, 400);
    assert!(!desc.contains("24:00"), "{desc}");
}

#[test]
fn c8_8_truthy_non_form_time_is_400_even_with_seconds() {
    let err = posted_err(with_basal(
        json!({"time": "1:00 PM", "timeAsSeconds": 46800, "value": 0.8}),
    ));
    assert_eq!(field_at(&err), "store.Synthetic.basal[0].time");
    let (status, desc) = v1_status_desc(&err);
    assert_eq!(status, 400);
    assert!(!desc.contains("1:00 PM"), "{desc}");
    assert!(!desc.contains("46800"), "{desc}");
    let mut doc = with_basal(json!({"time": "1:00 PM", "timeAsSeconds": 46800, "value": 0.8}));
    import_id(&mut doc, AAAA);
    let mut seen = HashSet::new();
    let skip = translate_import(doc, &ctx(), 0, &mut seen).expect_err("skip");
    assert!(matches!(skip.reason, ImportSkipReason::Pipeline(_)));
}

#[test]
fn c8_9_numeric_time_is_400() {
    let err = posted_err(with_basal(
        json!({"time": 3600, "timeAsSeconds": 3600, "value": 0.8}),
    ));
    assert_eq!(field_at(&err), "store.Synthetic.basal[0].time");
    assert_eq!(v1_status_desc(&err).0, 400);
}

#[test]
fn c8_10_falsy_time_uses_time_as_seconds() {
    let empty = posted(with_basal(
        json!({"time": "", "timeAsSeconds": 7200, "value": 0.8}),
    ));
    assert_eq!(basal_seconds(&empty), 7200);
    let null = posted(with_basal(
        json!({"time": null, "timeAsSeconds": 7200, "value": 0.8}),
    ));
    assert_eq!(basal_seconds(&null), 7200);
}

#[tokio::test]
async fn c8_11_junk_time_as_seconds_ignored_when_time_matches() {
    let (fx, stored) = round_trip(with_basal(
        json!({"time": "01:00", "timeAsSeconds": "x", "value": 0.8}),
    ))
    .await;
    assert_eq!(
        stored.core.values.stores[0].schedules.basal[0]
            .seconds
            .get(),
        3600
    );
    assert!(
        stored.stores_ns[0].basal[0]
            .as_ref()
            .is_none_or(|item| item.time_as_seconds_text.is_none())
    );
    let rebuilt = to_document(&stored);
    assert_eq!(
        rebuilt["store"]["Synthetic"]["basal"][0]["timeAsSeconds"].as_i64(),
        Some(3600)
    );
    fx.close().await;
}

#[tokio::test]
async fn c8_11_conflicting_string_time_as_seconds_not_kept() {
    let (fx, stored) = round_trip(with_basal(
        json!({"time": "01:00", "timeAsSeconds": "7200", "value": 0.8}),
    ))
    .await;
    assert_eq!(
        stored.core.values.stores[0].schedules.basal[0]
            .seconds
            .get(),
        3600
    );
    assert!(
        stored.stores_ns[0].basal[0]
            .as_ref()
            .is_none_or(|item| item.time_as_seconds_text.is_none())
    );
    let rebuilt = to_document(&stored);
    assert_eq!(
        rebuilt["store"]["Synthetic"]["basal"][0]["timeAsSeconds"].as_i64(),
        Some(3600)
    );
    fx.close().await;
}

#[tokio::test]
async fn c8_11_matching_string_time_as_seconds_kept() {
    let (fx, stored) = round_trip(with_basal(
        json!({"time": "01:00", "timeAsSeconds": "3600", "value": 0.8}),
    ))
    .await;
    let item = stored.stores_ns[0].basal[0].as_ref().expect("item");
    assert_eq!(item.time_as_seconds_text.as_deref(), Some("3600"));
    let rebuilt = to_document(&stored);
    assert_eq!(
        rebuilt["store"]["Synthetic"]["basal"][0]["timeAsSeconds"],
        json!("3600")
    );
    fx.close().await;
}

#[test]
fn c8_12_minutes_above_59_are_400() {
    let err = posted_err(with_basal(json!({"time": "01:75", "value": 0.8})));
    assert_eq!(field_at(&err), "store.Synthetic.basal[0].time");
    let (status, desc) = v1_status_desc(&err);
    assert_eq!(status, 400);
    assert!(!desc.contains("01:75"), "{desc}");
}

#[test]
fn c8_13_one_digit_hour_and_numeric_falsy_time() {
    let hour = posted(with_basal(json!({"time": "1:00", "value": 0.8})));
    assert_eq!(basal_seconds(&hour), 3600);
    let zero = posted(with_basal(
        json!({"time": 0, "timeAsSeconds": 7200, "value": 0.8}),
    ));
    assert_eq!(basal_seconds(&zero), 7200);
    let flag = posted(with_basal(
        json!({"time": false, "timeAsSeconds": 7200, "value": 0.8}),
    ));
    assert_eq!(basal_seconds(&flag), 7200);
}

#[test]
fn c8_14_fallback_requires_usable_time_as_seconds() {
    let missing = posted_err(with_basal(json!({"time": "", "value": 0.8})));
    assert_eq!(field_at(&missing), "store.Synthetic.basal[0].timeAsSeconds");
    let range = posted_err(with_basal(json!({"timeAsSeconds": 86400, "value": 0.8})));
    assert_eq!(field_at(&range), "store.Synthetic.basal[0].timeAsSeconds");
}

#[test]
fn c8_15_truthy_string_zero_time_is_400() {
    let err = posted_err(with_basal(
        json!({"time": "0", "timeAsSeconds": 0, "value": 0.8}),
    ));
    assert_eq!(field_at(&err), "store.Synthetic.basal[0].time");
}

#[tokio::test]
async fn c11_1_omitted_units_pin_site() {
    let mut doc = profile_p();
    doc.as_object_mut().expect("object").shift_remove("units");
    let write = posted(doc);
    assert_eq!(write.units, GlucoseUnit::MmolL);
    assert!(write.units_text.is_none());
    let fx = fx().await;
    let written = fx.write(vec![write]).await;
    let stored = load_one(&fx, written[0].id).await;
    assert_eq!(stored.core.values.units, GlucoseUnit::MmolL);
    assert!(stored.units_text.is_none());
    fx.close().await;
}

#[test]
fn c11_2_mgdl_units_keep_sens_value() {
    let mut doc = profile_p();
    doc["units"] = json!("mg/dL");
    doc["store"]["Synthetic"]["units"] = json!("mg/dL");
    let write = posted(doc);
    assert_eq!(write.units, GlucoseUnit::MgDl);
    assert_eq!(write.units_text.as_ref().map(|t| t.as_str()), Some("mg/dL"));
    let sens = write.stores[0].sens[0].0.value;
    assert_eq!(sens.unit(), GlucoseUnit::MgDl);
    assert_eq!(sens.value().get().to_bits(), 2.5f64.to_bits());
}

#[test]
fn c11_3_mmol_spelling_pins_mmol() {
    let write = posted(profile_p());
    assert_eq!(write.units, GlucoseUnit::MmolL);
    assert_eq!(write.units_text.as_ref().map(|t| t.as_str()), Some("mmol"));
}

#[test]
fn c11_4_import_omitted_units_use_source_site() {
    let mut doc = profile_p();
    doc.as_object_mut().expect("object").shift_remove("units");
    doc["store"]["Synthetic"]
        .as_object_mut()
        .expect("store")
        .shift_remove("units");
    import_id(&mut doc, AAAA);
    let mut seen = HashSet::new();
    let accepted = translate_import(doc, &ctx_mgdl(), 0, &mut seen).expect("import");
    assert_eq!(accepted.write.units, GlucoseUnit::MgDl);
    assert!(accepted.write.units_text.is_none());
}

#[test]
fn c11_5_unknown_units_posted_400_import_skip() {
    let mut doc = profile_p();
    doc["units"] = json!("foo");
    let err = posted_err(doc.clone());
    assert_eq!(v1_status_desc(&err).0, 400);
    import_id(&mut doc, AAAA);
    let mut good = profile_p();
    import_id(&mut good, BBBB);
    let mut seen = HashSet::new();
    let batch = translate_import_batch(vec![doc, good], &ctx(), &mut seen);
    assert_eq!(batch.skipped.len(), 1);
    assert_eq!(batch.writes.len(), 1);
}

#[tokio::test]
async fn c11_6_empty_units_pin_site_keep_text() {
    let mut doc = profile_p();
    doc["units"] = json!("");
    let write = posted(doc);
    assert_eq!(write.units, GlucoseUnit::MmolL);
    assert_eq!(write.units_text.as_ref().map(|t| t.as_str()), Some(""));
    let fx = fx().await;
    let written = fx.write(vec![write]).await;
    let stored = load_one(&fx, written[0].id).await;
    assert_eq!(stored.units_text.as_deref(), Some(""));
    fx.close().await;
}

#[test]
fn c11_7_unknown_store_units() {
    let mut doc = profile_p();
    doc["store"]["Synthetic"]["units"] = json!("foo");
    let err = posted_err(doc.clone());
    assert_eq!(field_at(&err), "store.Synthetic.units");
    import_id(&mut doc, AAAA);
    let mut seen = HashSet::new();
    let skip = translate_import(doc, &ctx(), 0, &mut seen).expect_err("skip");
    assert!(matches!(skip.reason, ImportSkipReason::Pipeline(_)));
}

#[test]
fn c11_8_empty_store_units_pin_profile() {
    let mut doc = profile_p();
    doc.as_object_mut().expect("object").shift_remove("units");
    doc["store"]["Synthetic"]["units"] = json!("");
    let write = posted(doc);
    assert_eq!(write.stores[0].units, GlucoseUnit::MmolL);
}

#[test]
fn c11_9_import_skips_counted_without_values() {
    let mut units = profile_p();
    units["units"] = json!("foo");
    import_id(&mut units, AAAA);
    let mut time = with_basal(json!({"time": "nope", "value": 0.8}));
    import_id(&mut time, BBBB);
    let mut good = profile_p();
    import_id(&mut good, CCCC);
    let mut seen = HashSet::new();
    let batch = translate_import_batch(vec![units, time, good], &ctx(), &mut seen);
    assert_eq!(batch.skipped.len(), 2);
    assert_eq!(batch.writes.len(), 1);
    for skip in &batch.skipped {
        let debug = format!("{skip:?}");
        let display = skip.to_string();
        assert!(!debug.contains("foo"), "{debug}");
        assert!(!display.contains("foo"), "{display}");
        assert!(!debug.contains("0.8"), "{debug}");
        assert!(!display.contains("0.8"), "{display}");
    }
}

#[tokio::test]
async fn c11_10_import_keeps_id_type() {
    let mut oid_doc = profile_p();
    oid_doc["_id"] = json!({"$oid": AAAA_UPPER});
    let mut seen = HashSet::new();
    let oid = translate_import(oid_doc, &ctx(), 0, &mut seen).expect("oid");
    let ns = oid.write.ns_id.as_ref().expect("id");
    assert_eq!(ns.as_str(), AAAA);
    assert_eq!(ns.id_kind(), 0);

    let mut hex_doc = profile_p();
    import_id(&mut hex_doc, AAAA_UPPER);
    let mut seen = HashSet::new();
    let hex = translate_import(hex_doc, &ctx(), 0, &mut seen).expect("hex");
    let ns = hex.write.ns_id.as_ref().expect("id");
    assert_eq!(ns.as_str(), AAAA_UPPER);
    assert_eq!(ns.id_kind(), 1);

    let mut text_doc = profile_p();
    import_id(&mut text_doc, "profile-z");
    let mut seen = HashSet::new();
    let text = translate_import(text_doc, &ctx(), 0, &mut seen).expect("text");
    let ns = text.write.ns_id.as_ref().expect("id");
    assert_eq!(ns.as_str(), "profile-z");
    assert_eq!(ns.id_kind(), 1);

    let fx_oid = fx().await;
    let written = fx_oid.write(vec![oid.write]).await;
    let stored = load_one(&fx_oid, written[0].id).await;
    assert_eq!(stored.ns_id.id_kind(), 0);
    assert_eq!(stored.ns_id.as_str(), AAAA);
    fx_oid.close().await;

    let fx_hex = fx().await;
    let written = fx_hex.write(vec![hex.write]).await;
    let stored = load_one(&fx_hex, written[0].id).await;
    assert_eq!(stored.ns_id.id_kind(), 1);
    assert_eq!(stored.ns_id.as_str(), AAAA_UPPER);
    fx_hex.close().await;
}

#[tokio::test]
async fn t1_translate_p_round_trip() {
    let write = posted(profile_p());
    let fx = fx().await;
    let written = fx.write(vec![write]).await;
    let stored = load_one(&fx, written[0].id).await;
    assert_eq!(stored.core.values.valid_from, Some(instant(T)));
    assert_eq!(stored.core.values.recorded_at, instant(T));
    assert_eq!(stored.core.values.stores[0].name.as_str(), "Synthetic");
    let sens = stored.core.values.stores[0].schedules.sens[0].value;
    assert_eq!(sens.unit(), GlucoseUnit::MmolL);
    assert_eq!(sens.value().get().to_bits(), 2.5f64.to_bits());
    let basal = stored.core.values.stores[0].schedules.basal[0];
    assert_eq!(basal.seconds.get(), 0);
    assert_eq!(basal.value.get().to_bits(), 0.8f64.to_bits());
    assert_eq!(stored.units_text.as_deref(), Some("mmol"));
    fx.close().await;
}

#[test]
fn t2_posted_id_rules() {
    let mut upper = profile_p();
    upper["_id"] = json!(AAAA_UPPER);
    let write = posted(upper);
    let ns = write.ns_id.expect("id");
    assert_eq!(ns.as_str(), AAAA);
    assert_eq!(ns.id_kind(), 0);

    let mut bad = profile_p();
    bad["_id"] = json!("profile-z");
    let err = posted_err(bad);
    assert!(matches!(
        err,
        ProfileTranslateError::InvalidId { doc: None }
    ));

    let mut null = profile_p();
    null["_id"] = json!(null);
    let write = posted(null);
    assert!(write.ns_id.is_none());
}

#[test]
fn t3_missing_dates() {
    let mut doc = profile_p();
    doc.as_object_mut()
        .expect("object")
        .shift_remove("created_at");
    doc.as_object_mut()
        .expect("object")
        .shift_remove("startDate");
    let write = posted(doc);
    assert_eq!(write.recorded_at, instant(T));
    assert!(write.valid_from.is_none());
}

#[test]
fn t3b_created_at_falsy_and_unparsable() {
    let mut zero = profile_p();
    zero["created_at"] = json!(0);
    assert_eq!(posted(zero).recorded_at, instant(T));
    let mut flag = profile_p();
    flag["created_at"] = json!(false);
    assert_eq!(posted(flag).recorded_at, instant(T));
    let mut bad = profile_p();
    bad["created_at"] = json!("nope");
    let err = posted_err(bad);
    assert_eq!(field_at(&err), "created_at");
    assert_eq!(v1_status_desc(&err).0, 400);
}

#[tokio::test]
async fn t4_is_valid_false_hidden_from_current() {
    let mut doc = profile_p();
    doc["isValid"] = json!(false);
    let write = posted(doc);
    assert_eq!(write.validity, Validity::Deleted);
    let fx = fx().await;
    fx.write(vec![write]).await;
    assert!(fx.store.current().await.expect("current").is_none());
    fx.close().await;
}

#[test]
fn t5_profile_extra_unknown_keys() {
    let mut doc = profile_p();
    doc["loopSettings"] = json!({"dosingEnabled": true});
    doc["customFlag"] = json!(1);
    doc["mills"] = json!("1768464000000");
    let write = posted(doc);
    json_eq(
        write.extra.as_text(),
        json!({
            "loopSettings": {"dosingEnabled": true},
            "customFlag": 1,
            "mills": "1768464000000"
        }),
    );
    assert_eq!(write.units, GlucoseUnit::MmolL);
    assert_eq!(write.stores[0].name.as_str(), "Synthetic");
}

#[test]
fn t6_too_many_documents() {
    let docs: Vec<Value> = (0..10_001).map(|_| profile_p()).collect();
    let err = translate_posted_batch(Value::Array(docs), instant(T), SITE).expect_err("too many");
    assert!(matches!(
        err,
        ProfileTranslateError::Pipeline(PipelineError::TooManyDocuments { what: "profiles" })
    ));
    let (status, value) = v1_json(&err);
    assert_eq!(status, 400);
    assert_eq!(value["message"], "Too many profiles");
    let ok: Vec<Value> = (0..10_000).map(|_| profile_p()).collect();
    let writes = translate_posted_batch(Value::Array(ok), instant(T), SITE).expect("10000");
    assert_eq!(writes.len(), 10_000);
}

#[tokio::test]
async fn t7_same_batch_duplicate_id_is_store_error() {
    let mut a = profile_p();
    a["_id"] = json!(AAAA);
    let mut b = profile_p();
    b["_id"] = json!(AAAA);
    let writes = translate_posted_batch(json!([a, b]), instant(T), SITE).expect("translate");
    let fx = fx().await;
    let err = fx
        .store
        .write(t1scout_core::audit::test_audit_context(), writes)
        .await
        .expect_err("duplicate");
    assert!(matches!(err, NsProfileError::DuplicateId), "{err:?}");
    assert_eq!(count(fx.pool(), "profile").await, 0);
    assert_eq!(last(fx.pool()).await, 0);
    fx.close().await;
}

#[test]
fn t8_loop_string_numbers() {
    let mut doc = profile_p();
    doc["store"]["Synthetic"]["carbs_hr"] = json!("0");
    doc["store"]["Synthetic"]["delay"] = json!("0");
    let write = posted(doc);
    assert_eq!(
        write.stores[0].carbs_hr.expect("carbs").get().to_bits(),
        0.0f64.to_bits()
    );
    assert_eq!(
        write.stores[0].delay.expect("delay").get().to_bits(),
        0.0f64.to_bits()
    );
    assert_eq!(
        write.stores[0]
            .ns
            .carbs_hr_text
            .as_ref()
            .map(|t| t.as_str()),
        Some("0")
    );
    assert_eq!(
        write.stores[0].ns.delay_text.as_ref().map(|t| t.as_str()),
        Some("0")
    );
}

#[test]
fn t9_hhmmss_ignores_seconds() {
    let write = posted(with_basal(json!({"time": "01:00:30", "value": 0.8})));
    assert_eq!(basal_seconds(&write), 3600);
}

#[test]
fn t10_store_and_schedule_caps() {
    let mut stores = serde_json::Map::new();
    for i in 0..65 {
        stores.insert(format!("S{i}"), json!({"units": "mmol"}));
    }
    let mut doc = profile_p();
    doc["store"] = Value::Object(stores);
    let err = posted_err(doc);
    assert_eq!(field_at(&err), "store");
    assert_eq!(field_reason(&err), &Reason::Cast(CastError::TooManyStores));

    let items: Vec<Value> = (0..289)
        .map(|_| json!({"time": "00:00", "value": 0.8}))
        .collect();
    let mut doc = profile_p();
    doc["store"]["Synthetic"]["basal"] = Value::Array(items);
    let err = posted_err(doc);
    assert_eq!(field_at(&err), "store.Synthetic.basal");
    assert_eq!(
        field_reason(&err),
        &Reason::Cast(CastError::TooManyScheduleItems)
    );
}

#[test]
fn t11_identifier_and_flag_types() {
    let mut doc = profile_p();
    doc["identifier"] = json!("x".repeat(1025));
    let err = posted_err(doc);
    assert_eq!(
        field_reason(&err),
        &Reason::Cast(CastError::TooLong { max: 1024 })
    );
    assert_eq!(v1_status_desc(&err).0, 400);
    let mut flag = profile_p();
    flag["isReadOnly"] = json!("true");
    let err = posted_err(flag);
    assert_eq!(v1_status_desc(&err).0, 400);
}

#[test]
fn t12_import_id_required_and_typed() {
    let mut seen = HashSet::new();
    let skip = translate_import(profile_p(), &ctx(), 0, &mut seen).expect_err("missing");
    assert!(matches!(skip.reason, ImportSkipReason::MissingId));

    let mut null = profile_p();
    null["_id"] = json!(null);
    let skip = translate_import(null, &ctx(), 1, &mut seen).expect_err("null");
    assert!(matches!(skip.reason, ImportSkipReason::UnsupportedId));

    let mut num = profile_p();
    num["_id"] = json!(1);
    let skip = translate_import(num, &ctx(), 2, &mut seen).expect_err("number");
    assert!(matches!(skip.reason, ImportSkipReason::UnsupportedId));
}

#[test]
fn t13_error_mapping_every_variant() {
    let pipeline = posted_err({
        let mut doc = profile_p();
        doc["units"] = json!("foo");
        doc
    });
    let invalid = posted_err({
        let mut doc = profile_p();
        doc["_id"] = json!("profile-z");
        doc
    });
    for err in [&pipeline, &invalid] {
        match err {
            ProfileTranslateError::Pipeline(_) | ProfileTranslateError::InvalidId { .. } => {}
        }
        let text = format!("{err} {:?}", v1_json(err).1);
        assert!(!text.contains("foo"), "{text}");
        assert!(!text.contains("profile-z"), "{text}");
        assert!(!text.contains("0.8"), "{text}");
    }
}

#[test]
fn t14_batch_shapes() {
    let one = translate_posted_batch(profile_p(), instant(T), SITE).expect("object");
    assert_eq!(one.len(), 1);
    let arr = translate_posted_batch(json!([profile_p()]), instant(T), SITE).expect("array");
    assert_eq!(arr.len(), 1);
    let empty = translate_posted_batch(json!([]), instant(T), SITE).expect("empty");
    assert!(empty.is_empty());
    let err = translate_posted_batch(json!([5]), instant(T), SITE).expect_err("scalar element");
    assert_eq!(v1_json(&err).0, 400);
}

#[test]
fn t15_unparsable_start_date() {
    let mut doc = profile_p();
    doc["startDate"] = json!("nope");
    let err = posted_err(doc);
    assert_eq!(field_at(&err), "startDate");
    assert_eq!(v1_status_desc(&err).0, 400);
}

/// Epoch outside [`DocInstant`]. Pins the field reason of the shared instant helper.
#[test]
fn profile_start_date_beyond_doc_instant_reason_pinned() {
    let mut doc = profile_p();
    doc["startDate"] = json!(253_402_207_201_000_i64);
    let err = posted_err(doc);
    assert_eq!(field_at(&err), "startDate");
    assert_eq!(field_reason(&err), &Reason::Cast(CastError::OutOfRange));
    assert_eq!(
        err.to_string(),
        "bad value in field startDate: number is out of range"
    );
    assert_eq!(v1_status_desc(&err).0, 400);
}

#[test]
fn t15b_start_date_bool_and_number() {
    let mut bad = profile_p();
    bad["startDate"] = json!(true);
    let err = posted_err(bad);
    assert_eq!(field_at(&err), "startDate");
    let mut num = profile_p();
    num["startDate"] = json!(T);
    assert_eq!(posted(num).valid_from, Some(instant(T)));
}

#[test]
fn t16_glucose_out_of_range() {
    let mut doc = profile_p();
    doc["store"]["Synthetic"]["sens"][0]["value"] = json!(1e308);
    let err = posted_err(doc);
    assert_eq!(
        field_reason(&err),
        &Reason::Cast(CastError::GlucoseOutOfRange)
    );
    assert_eq!(v1_status_desc(&err).0, 400);
}

#[tokio::test]
async fn t17_srv_stamps_stay_out_of_extra() {
    let mut doc = profile_p();
    doc["srvModified"] = json!(1);
    doc["srvCreated"] = json!(2);
    doc["_id"] = json!(null);
    let write = posted(doc.clone());
    assert!(write.extra.as_text().is_none());
    let fx = fx().await;
    let written = fx.write(vec![write]).await;
    let stored = load_one(&fx, written[0].id).await;
    assert_eq!(stored.core.modified_at, stored.core.server_created_at);
    assert_eq!(stored.core.modified_at, Some(EpochMillis::new(T)));
    fx.close().await;

    import_id(&mut doc, AAAA);
    let mut seen = HashSet::new();
    let accepted = translate_import(doc, &ctx(), 0, &mut seen).expect("import");
    assert!(accepted.write.extra.as_text().is_none());
    assert_eq!(accepted.srv_created, Some(json!(2)));
    assert_eq!(accepted.srv_modified, Some(json!(1)));
}

#[test]
fn t18_batch_field_path_has_index() {
    let mut second = profile_p();
    second["store"]["Synthetic"]["basal"] = json!([
        {"time": "00:00", "value": 0.8, "timeAsSeconds": 0},
        {"time": "01:00", "value": "x"}
    ]);
    let err =
        translate_posted_batch(json!([profile_p(), second]), instant(T), SITE).expect_err("field");
    assert_eq!(field_at(&err), "[1].store.Synthetic.basal[1].value");
    let (_, desc) = v1_status_desc(&err);
    assert!(!desc.contains("\"x\""), "{desc}");
    assert!(desc.contains("expected a number"), "{desc}");
}

#[test]
fn t18b_single_object_field_path() {
    let mut doc = profile_p();
    doc["store"]["Synthetic"]["sens"][0]["value"] = json!("x");
    let err = posted_err(doc);
    assert_eq!(field_at(&err), "store.Synthetic.sens[0].value");
}

#[test]
fn t19_posted_id_never_echoed() {
    for id in [json!({"$oid": AAAA}), json!(""), json!(123)] {
        let mut doc = profile_p();
        doc["_id"] = id.clone();
        let err = posted_err(doc);
        assert!(matches!(err, ProfileTranslateError::InvalidId { .. }));
        let text = format!("{err} {:?}", v1_json(&err).1);
        let id_text = id.to_string();
        assert!(!text.contains(&id_text), "{text}");
        assert!(!text.contains(AAAA), "{text}");
        assert!(!text.contains("123"), "{text}");
    }
}

#[tokio::test]
async fn t20_store_shape_and_order() {
    let mut array = profile_p();
    array["store"] = json!([]);
    let err = posted_err(array);
    assert_eq!(field_at(&err), "store");

    let mut absent = profile_p();
    absent
        .as_object_mut()
        .expect("object")
        .shift_remove("store");
    assert!(posted(absent).stores.is_empty());

    let mut long = profile_p();
    let name = "n".repeat(257);
    long["store"] = json!({ name: {"units": "mmol"} });
    let err = posted_err(long);
    assert_eq!(field_at(&err), "store");
    assert_eq!(
        field_reason(&err),
        &Reason::Cast(CastError::TooLong { max: 256 })
    );

    let mut profile = profile_p();
    profile["defaultProfile"] = json!(5);
    assert_eq!(v1_status_desc(&posted_err(profile)).0, 400);

    let mut flag = profile_p();
    flag["isValid"] = json!("false");
    assert_eq!(v1_status_desc(&posted_err(flag)).0, 400);

    let mut ordered = profile_p();
    ordered["store"] = json!({
        "B": {
            "dia": 5, "timezone": "UTC", "units": "mmol",
            "basal": [{"time": "00:00", "value": 0.8, "timeAsSeconds": 0}],
            "carbratio": [{"time": "00:00", "value": 10, "timeAsSeconds": 0}],
            "sens": [{"time": "00:00", "value": 2.5, "timeAsSeconds": 0}],
            "target_low": [{"time": "00:00", "value": 5, "timeAsSeconds": 0}],
            "target_high": [{"time": "00:00", "value": 7, "timeAsSeconds": 0}]
        },
        "A": {
            "dia": 5, "timezone": "UTC", "units": "mmol",
            "basal": [{"time": "00:00", "value": 0.8, "timeAsSeconds": 0}],
            "carbratio": [{"time": "00:00", "value": 10, "timeAsSeconds": 0}],
            "sens": [{"time": "00:00", "value": 2.5, "timeAsSeconds": 0}],
            "target_low": [{"time": "00:00", "value": 5, "timeAsSeconds": 0}],
            "target_high": [{"time": "00:00", "value": 7, "timeAsSeconds": 0}]
        }
    });
    let write = posted(ordered);
    assert_eq!(write.stores[0].name.as_str(), "B");
    assert_eq!(write.stores[1].name.as_str(), "A");
    let fx = fx().await;
    let written = fx.write(vec![write]).await;
    let stored = load_one(&fx, written[0].id).await;
    assert_eq!(stored.core.values.stores[0].name.as_str(), "B");
    assert_eq!(stored.core.values.stores[1].name.as_str(), "A");
    fx.close().await;
}

#[test]
fn t21_units_case_and_whitespace() {
    let mut upper = profile_p();
    upper["units"] = json!("MMOL");
    let write = posted(upper);
    assert_eq!(write.units, GlucoseUnit::MmolL);
    assert_eq!(write.units_text.as_ref().map(|t| t.as_str()), Some("MMOL"));
    let mut spaced = profile_p();
    spaced["units"] = json!(" mmol");
    assert_eq!(v1_status_desc(&posted_err(spaced)).0, 400);
}

#[test]
fn t22_extra_over_limit() {
    let mut doc = profile_p();
    doc["customFlag"] = json!("x".repeat(EXTRA_LIMITS.level_bytes + 1));
    let err = translate_posted_batch(json!([doc]), instant(T), SITE).expect_err("extra");
    assert!(matches!(
        err,
        ProfileTranslateError::Pipeline(PipelineError::Extra { doc: Some(0), .. })
    ));
    assert_eq!(v1_json(&err).0, 400);
}

#[test]
fn t23_import_seen_and_bad_oid() {
    let mut first = profile_p();
    import_id(&mut first, AAAA);
    let mut seen = HashSet::new();
    let batch = translate_import_batch(vec![first], &ctx(), &mut seen);
    assert_eq!(batch.writes.len(), 1);
    let mut second = profile_p();
    import_id(&mut second, AAAA);
    let batch = translate_import_batch(vec![second], &ctx(), &mut seen);
    assert_eq!(batch.skipped.len(), 1);
    assert!(matches!(
        batch.skipped[0].reason,
        ImportSkipReason::DuplicateId
    ));

    let mut bad = profile_p();
    bad["_id"] = json!({"$oid": "zzzzzzzzzzzzzzzzzzzzzzzz"});
    let mut seen = HashSet::new();
    let skip = translate_import(bad, &ctx(), 0, &mut seen).expect_err("oid");
    assert!(matches!(skip.reason, ImportSkipReason::UnsupportedId));
}

#[test]
fn t23b_failed_import_does_not_reserve_id() {
    let mut bad = profile_p();
    bad["units"] = json!("foo");
    import_id(&mut bad, CCCC);
    let mut good = profile_p();
    import_id(&mut good, CCCC);
    let mut seen = HashSet::new();
    let batch = translate_import_batch(vec![bad, good], &ctx(), &mut seen);
    assert_eq!(batch.writes.len(), 1);
    assert_eq!(batch.skipped.len(), 1);
    assert!(matches!(
        batch.skipped[0].reason,
        ImportSkipReason::Pipeline(_)
    ));
    assert_eq!(seen.len(), 1);
    assert!(seen.contains(CCCC));
}

#[test]
fn t24_over_long_import_string_id_is_capped() {
    let long_id = "x".repeat(1025);
    let mut doc = profile_p();
    import_id(&mut doc, &long_id);
    let mut seen = HashSet::new();
    let skip = translate_import(doc, &ctx(), 0, &mut seen).expect_err("skip");
    let id = skip.id.as_deref().expect("id");
    assert_eq!(id, cap_text(&long_id));
    assert_eq!(id.chars().count(), MAX_ERROR_TEXT);
    assert!(id.ends_with('…'));
    assert!(!skip.to_string().contains(&long_id), "{}", skip);
}

#[test]
fn t25_non_object_import_doc_is_pipeline_skip() {
    let mut seen = HashSet::new();
    let skip = translate_import(json!(42), &ctx(), 3, &mut seen).expect_err("skip");
    assert!(matches!(skip.reason, ImportSkipReason::Pipeline(_)));
}

fn extra_level(err: &ProfileTranslateError) -> &str {
    match err {
        ProfileTranslateError::Pipeline(PipelineError::Extra {
            err: ExtraError::LevelTooLarge { level, .. } | ExtraError::TooManyKeys { level, .. },
            ..
        }) => level,
        other => panic!("expected extra level, got {other:?}"),
    }
}

fn sized_extra(bytes: usize) -> Value {
    let overhead = r#"{"k":""}"#.len();
    json!({ "k": "x".repeat(bytes - overhead) })
}

async fn round_trip(doc: Value) -> (Fx, NsProfile) {
    let write = posted(doc);
    let fx = fx().await;
    let written = fx.write(vec![write]).await;
    let stored = load_one(&fx, written[0].id).await;
    (fx, stored)
}

fn loop_l7() -> Value {
    json!([{
        "defaultProfile": "Synthetic",
        "startDate": "2026-01-15T08:00:00Z",
        "mills": "1768464000000",
        "units": "mmol",
        "enteredBy": "loop://synthetic",
        "timeZone": "UTC",
        "loopSettings": {
            "dosingEnabled": true,
            "maximumBasalRatePerHour": 3,
            "maximumBolus": 5,
            "minimumBGGuard": 4,
            "deviceToken": "synthetic-token",
            "bundleIdentifier": "org.synthetic.loop",
            "dosingStrategy": "automaticBolus"
        },
        "store": {
            "Synthetic": {
                "dia": 6,
                "carbs_hr": "0",
                "delay": "0",
                "timezone": "UTC",
                "units": "mmol",
                "basal": [{"time": "00:00", "value": 0.8, "timeAsSeconds": 0}],
                "carbratio": [{"time": "00:00", "value": 10, "timeAsSeconds": 0}],
                "sens": [{"time": "00:00", "value": 2.5, "timeAsSeconds": 0}],
                "target_low": [{"time": "00:00", "value": 4, "timeAsSeconds": 0}],
                "target_high": [{"time": "00:00", "value": 7, "timeAsSeconds": 0}]
            }
        }
    }])
}

fn trio_t9() -> Value {
    json!({
        "defaultProfile": "default",
        "startDate": "2026-01-15T08:00:00.000Z",
        "mills": 1_768_464_000_000i64,
        "units": "mmol",
        "enteredBy": "Trio",
        "bundleIdentifier": "org.synthetic.trio",
        "deviceToken": "synthetic-token",
        "isAPNSProduction": false,
        "overridePresets": [{"name": "Synthetic", "duration": 60, "percentage": 90, "target": 6}],
        "teamID": "SYNTHETIC",
        "expirationDate": "2026-12-31T00:00:00.000Z",
        "store": {
            "default": {
                "dia": 6,
                "carbs_hr": 20,
                "delay": 20,
                "timezone": "UTC",
                "units": "mmol",
                "basal": [{"time": "00:00", "value": 0.8, "timeAsSeconds": 0}],
                "carbratio": [{"time": "00:00", "value": 10, "timeAsSeconds": 0}],
                "sens": [{"time": "00:00", "value": 2.5, "timeAsSeconds": 0}],
                "target_low": [{"time": "00:00", "value": 5, "timeAsSeconds": 0}],
                "target_high": [{"time": "00:00", "value": 7, "timeAsSeconds": 0}]
            }
        }
    })
}

fn aaps_item(hour: u32, value: Value) -> Value {
    json!({
        "time": format!("{hour:02}:00"),
        "value": value,
        "timeAsSeconds": hour * 3600
    })
}

fn aaps_profile() -> Value {
    let hours: Vec<u32> = (0..24).collect();
    json!({
        "defaultProfile": "Synthetic",
        "startDate": "2026-01-15T08:00:00.000Z",
        "created_at": "2026-01-15T08:00:00.000Z",
        "units": "mmol",
        "store": {
            "Synthetic": {
                "dia": 6,
                "carbs_hr": 20,
                "delay": 20,
                "timezone": "UTC",
                "units": "mmol",
                "basal": hours.iter().map(|h| aaps_item(*h, json!(0.8))).collect::<Vec<_>>(),
                "carbratio": hours.iter().map(|h| aaps_item(*h, json!(10))).collect::<Vec<_>>(),
                "sens": hours.iter().map(|h| aaps_item(*h, json!(2.5))).collect::<Vec<_>>(),
                "target_low": hours.iter().map(|h| aaps_item(*h, json!(5))).collect::<Vec<_>>(),
                "target_high": hours.iter().map(|h| aaps_item(*h, json!(7))).collect::<Vec<_>>()
            }
        }
    })
}

#[tokio::test]
async fn d13_store_extra_via_translate() {
    let mut doc = profile_p();
    doc["store"]["Synthetic"]["insulinType"] = json!("synthetic");
    let (fx, stored) = round_trip(doc).await;
    json_eq(
        stored.stores_ns[0].extra.as_deref(),
        json!({"insulinType": "synthetic"}),
    );
    assert!(stored.extra.is_none());
    fx.close().await;
}

#[tokio::test]
async fn d14_item_extra_via_translate() {
    let mut doc = profile_p();
    doc["store"]["Synthetic"]["basal"] =
        json!([{"time": "0:00", "value": 0.8, "timeAsSeconds": 0, "note": "synthetic"}]);
    let (fx, stored) = round_trip(doc).await;
    let item = stored.stores_ns[0].basal[0].as_ref().expect("item");
    json_eq(item.extra.as_deref(), json!({"note": "synthetic"}));
    assert_eq!(item.time_text.as_deref(), Some("0:00"));
    fx.close().await;
}

#[tokio::test]
async fn d15_store_units_text() {
    let (fx, stored) = round_trip(profile_p()).await;
    assert_eq!(stored.core.values.stores[0].units, GlucoseUnit::MmolL);
    assert_eq!(stored.stores_ns[0].units_text.as_deref(), Some("mmol"));
    fx.close().await;

    let mut absent = profile_p();
    absent["store"]["Synthetic"]
        .as_object_mut()
        .expect("store")
        .shift_remove("units");
    let (fx, stored) = round_trip(absent).await;
    assert!(stored.stores_ns[0].units_text.is_none());
    assert_eq!(stored.core.values.stores[0].units, GlucoseUnit::MmolL);
    fx.close().await;

    let mut bad = profile_p();
    bad["store"]["Synthetic"]["units"] = json!("foo");
    let err = posted_err(bad);
    assert_eq!(field_at(&err), "store.Synthetic.units");
    assert_eq!(v1_status_desc(&err).0, 400);
}

#[tokio::test]
async fn d16_string_numbers() {
    let mut doc = profile_p();
    doc["store"]["Synthetic"]["carbs_hr"] = json!("0");
    doc["store"]["Synthetic"]["delay"] = json!("0");
    doc["store"]["Synthetic"]["dia"] = json!("6");
    doc["store"]["Synthetic"]["basal"][0]["value"] = json!("0.8");
    doc["store"]["Synthetic"]["basal"][0]["timeAsSeconds"] = json!("0");
    let write = posted(doc.clone());
    assert_eq!(
        write.stores[0].carbs_hr.expect("carbs").get().to_bits(),
        0.0f64.to_bits()
    );
    assert_eq!(
        write.stores[0].delay.expect("delay").get().to_bits(),
        0.0f64.to_bits()
    );
    assert_eq!(
        write.stores[0].dia.expect("dia").get().to_bits(),
        6.0f64.to_bits()
    );
    let (fx, stored) = round_trip(doc).await;
    assert_eq!(stored.stores_ns[0].carbs_hr_text.as_deref(), Some("0"));
    assert_eq!(stored.stores_ns[0].delay_text.as_deref(), Some("0"));
    assert_eq!(stored.stores_ns[0].dia_text.as_deref(), Some("6"));
    let item = stored.stores_ns[0].basal[0].as_ref().expect("item");
    assert_eq!(item.value_text.as_deref(), Some("0.8"));
    assert_eq!(item.time_as_seconds_text.as_deref(), Some("0"));
    fx.close().await;

    let mut numbered = profile_p();
    numbered["store"]["Synthetic"]["carbs_hr"] = json!(0);
    let write = posted(numbered);
    assert!(write.stores[0].ns.carbs_hr_text.is_none());

    let long = "0".repeat(1025);
    let mut over_dia = profile_p();
    over_dia["store"]["Synthetic"]["dia"] = json!(long.clone());
    let err = posted_err(over_dia.clone());
    assert_eq!(field_at(&err), "store.Synthetic.dia");
    assert_eq!(v1_status_desc(&err).0, 400);
    let mut over_value = profile_p();
    over_value["store"]["Synthetic"]["basal"][0]["value"] = json!(long.clone());
    let err = posted_err(over_value.clone());
    assert_eq!(field_at(&err), "store.Synthetic.basal[0].value");
    let mut over_carbs = profile_p();
    over_carbs["store"]["Synthetic"]["carbs_hr"] = json!(long.clone());
    let err = posted_err(over_carbs);
    assert_eq!(field_at(&err), "store.Synthetic.carbs_hr");
    assert_eq!(v1_status_desc(&err).0, 400);
    let mut over_tas = profile_p();
    over_tas["store"]["Synthetic"]["basal"][0] = json!({"value": 0.8, "timeAsSeconds": long});
    let err = posted_err(over_tas);
    assert_eq!(field_at(&err), "store.Synthetic.basal[0].timeAsSeconds");
    assert_eq!(v1_status_desc(&err).0, 400);
    import_id(&mut over_dia, AAAA);
    import_id(&mut over_value, BBBB);
    let mut good = profile_p();
    import_id(&mut good, CCCC);
    let mut seen = HashSet::new();
    let batch = translate_import_batch(vec![over_dia, over_value, good], &ctx(), &mut seen);
    assert_eq!(batch.skipped.len(), 2);
    assert_eq!(batch.writes.len(), 1);
}

#[tokio::test]
async fn d17_extra_caps() {
    let mut store_over = profile_p();
    let Value::Object(pad) = sized_extra(EXTRA_LIMITS.level_bytes + 1) else {
        panic!("object");
    };
    store_over["store"]["Synthetic"]
        .as_object_mut()
        .expect("store")
        .extend(pad);
    let err = posted_err(store_over);
    assert_eq!(extra_level(&err), "store.Synthetic");
    assert_eq!(v1_status_desc(&err).0, 400);

    let mut item_over = profile_p();
    let item = item_over["store"]["Synthetic"]["basal"][0]
        .as_object_mut()
        .expect("item");
    for i in 0..257 {
        item.insert(format!("k{i}"), json!(0));
    }
    let err = posted_err(item_over);
    assert_eq!(extra_level(&err), "store.Synthetic.basal[0]");
    assert_eq!(v1_status_desc(&err).0, 400);

    let mut budget = profile_p();
    budget["docPad"] = sized_extra(120 * 1024);
    budget["store"]["Synthetic"]["storePad"] = sized_extra(120 * 1024);
    budget["store"]["Synthetic"]["basal"] = json!([
        {"time": "00:00", "value": 0.8, "timeAsSeconds": 0, "itemPad": sized_extra(120 * 1024)["k"]},
        {"time": "01:00", "value": 0.8, "timeAsSeconds": 3600, "itemPad": sized_extra(120 * 1024)["k"]},
        {"time": "02:00", "value": 0.8, "timeAsSeconds": 7200, "itemPad": sized_extra(120 * 1024)["k"]}
    ]);
    let err = posted_err(budget.clone());
    assert!(matches!(
        err,
        ProfileTranslateError::Pipeline(PipelineError::Extra {
            err: ExtraError::DocumentTooLarge { .. },
            ..
        })
    ));
    assert_eq!(v1_status_desc(&err).0, 400);

    import_id(&mut budget, AAAA);
    let mut good = profile_p();
    import_id(&mut good, BBBB);
    let mut seen = HashSet::new();
    let batch = translate_import_batch(vec![budget, good], &ctx(), &mut seen);
    assert_eq!(batch.skipped.len(), 1);
    assert_eq!(batch.writes.len(), 1);
    let fx = fx().await;
    let writes: Vec<NsProfileWrite> = batch.writes.into_iter().map(|row| row.write).collect();
    fx.write(writes).await;
    assert_eq!(count(fx.pool(), "profile").await, 1);
    fx.close().await;
}

#[tokio::test]
async fn d18_time_text() {
    let write = posted(with_basal(json!({"time": "01:00:30", "value": 0.8})));
    assert_eq!(basal_seconds(&write), 3600);
    assert_eq!(
        write.stores[0].basal[0]
            .1
            .time_text
            .as_ref()
            .map(|t| t.as_str()),
        Some("01:00:30")
    );

    let write = posted(with_basal(json!({"timeAsSeconds": 3600, "value": 0.8})));
    assert!(write.stores[0].basal[0].1.time_text.is_none());

    let err = posted_err(with_basal(json!({"time": "t".repeat(1025), "value": 0.8})));
    assert_eq!(field_at(&err), "store.Synthetic.basal[0].time");
    assert_eq!(v1_status_desc(&err).0, 400);

    let write = posted(with_basal(json!({"time": "0:00", "value": 0.8})));
    assert_eq!(
        write.stores[0].basal[0]
            .1
            .time_text
            .as_ref()
            .map(|t| t.as_str()),
        Some("0:00")
    );

    let (fx, stored) = round_trip(with_basal(json!({"time": "00:00", "value": 0.8}))).await;
    assert!(
        stored.stores_ns[0].basal[0]
            .as_ref()
            .is_none_or(|item| item.time_text.is_none())
    );
    let rebuilt = to_document(&stored);
    assert_eq!(
        rebuilt["store"]["Synthetic"]["basal"][0]["time"],
        json!("00:00")
    );
    fx.close().await;

    let (fx, stored) = round_trip(with_basal(json!({"timeAsSeconds": 3630, "value": 0.8}))).await;
    let rebuilt = to_document(&stored);
    assert_eq!(
        rebuilt["store"]["Synthetic"]["basal"][0]["time"],
        json!("01:00")
    );
    assert_eq!(
        rebuilt["store"]["Synthetic"]["basal"][0]["timeAsSeconds"].as_i64(),
        Some(3630)
    );
    fx.close().await;
}

#[tokio::test]
async fn d19_loop_l7() {
    let input = loop_l7();
    let writes = translate_posted_batch(input.clone(), instant(T), SITE).expect("translate");
    let fx = fx().await;
    let written = fx.write(writes).await;
    let stored = load_one(&fx, written[0].id).await;
    let rebuilt = to_document(&stored);
    let id = rebuilt["_id"].as_str().expect("id");
    assert_eq!(id.len(), 24);
    assert!(id.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(rebuilt["mills"], json!("1768464000000"));
    assert_eq!(rebuilt["store"]["Synthetic"]["carbs_hr"], json!("0"));
    assert_eq!(rebuilt["store"]["Synthetic"]["delay"], json!("0"));
    assert_eq!(rebuilt["loopSettings"], input[0]["loopSettings"]);
    assert_eq!(rebuilt["enteredBy"], json!("loop://synthetic"));
    assert_eq!(rebuilt["timeZone"], json!("UTC"));
    assert_eq!(rebuilt["store"]["Synthetic"]["units"], json!("mmol"));
    assert_eq!(rebuilt["store"]["Synthetic"]["dia"].as_i64(), Some(6));
    for kind in ["basal", "carbratio", "sens", "target_low", "target_high"] {
        assert_eq!(
            rebuilt["store"]["Synthetic"][kind][0]["time"],
            json!("00:00")
        );
        assert_eq!(
            rebuilt["store"]["Synthetic"][kind][0]["timeAsSeconds"].as_i64(),
            Some(0)
        );
    }
    assert_eq!(
        rebuilt["store"]["Synthetic"]["basal"][0]["value"].as_f64(),
        Some(0.8)
    );
    assert_eq!(
        stored.core.values.stores[0]
            .carbs_hr
            .expect("carbs")
            .get()
            .to_bits(),
        0.0f64.to_bits()
    );
    assert_eq!(
        stored.core.values.stores[0]
            .delay
            .expect("delay")
            .get()
            .to_bits(),
        0.0f64.to_bits()
    );
    let mut expected = input[0].clone();
    expected["_id"] = json!(stored.ns_id.as_str());
    expected["created_at"] = rebuilt["created_at"].clone();
    expected["startDate"] = json!("2026-01-15T08:00:00.000Z");
    assert_eq!(rebuilt, expected);
    fx.close().await;
}

#[tokio::test]
async fn d20_trio_t9() {
    let input = trio_t9();
    let write = posted(input.clone());
    let fx = fx().await;
    let written = fx.write(vec![write]).await;
    let stored = load_one(&fx, written[0].id).await;
    let rebuilt = to_document(&stored);
    let id = rebuilt["_id"].as_str().expect("id");
    assert_eq!(id.len(), 24);
    assert_eq!(rebuilt["defaultProfile"], json!("default"));
    assert_eq!(rebuilt["enteredBy"], json!("Trio"));
    assert_eq!(rebuilt["mills"].as_i64(), Some(1_768_464_000_000));
    assert_eq!(rebuilt["store"]["default"]["carbs_hr"].as_i64(), Some(20));
    assert_eq!(rebuilt["store"]["default"]["delay"].as_i64(), Some(20));
    assert_eq!(rebuilt["store"]["default"]["dia"].as_i64(), Some(6));
    let extra: Value = serde_json::from_str(stored.extra.as_deref().expect("extra")).expect("json");
    assert_eq!(
        extra,
        json!({
            "bundleIdentifier": "org.synthetic.trio",
            "deviceToken": "synthetic-token",
            "isAPNSProduction": false,
            "overridePresets": [{"name": "Synthetic", "duration": 60, "percentage": 90, "target": 6}],
            "teamID": "SYNTHETIC",
            "expirationDate": "2026-12-31T00:00:00.000Z",
            "mills": 1_768_464_000_000i64,
            "enteredBy": "Trio"
        })
    );
    assert_eq!(stored.core.values.stores[0].name.as_str(), "default");
    let mut expected = input;
    expected["_id"] = json!(stored.ns_id.as_str());
    expected["created_at"] = rebuilt["created_at"].clone();
    expected["startDate"] = json!("2026-01-15T08:00:00.000Z");
    assert_eq!(rebuilt, expected);
    fx.close().await;

    let mut spelled = trio_t9();
    spelled["store"]["default"]["carbs_hr"] = json!("20");
    let (fx, stored) = round_trip(spelled).await;
    let rebuilt = to_document(&stored);
    assert_eq!(rebuilt["store"]["default"]["carbs_hr"], json!("20"));
    assert_eq!(
        stored.core.values.stores[0]
            .carbs_hr
            .expect("carbs")
            .get()
            .to_bits(),
        20.0f64.to_bits()
    );
    fx.close().await;
}

#[test]
fn d22_module_doc() {
    let doc = include_str!("translate.rs");
    assert!(!doc.contains("wait for the store"));
    assert!(doc.contains("companions"));
    assert!(doc.contains("route"));
    assert!(doc.contains("import runner"));
}

#[tokio::test]
async fn d23_canonical_elision() {
    let input = aaps_profile();
    let (fx, stored) = round_trip(input.clone()).await;
    assert_eq!(count(fx.pool(), "ns_profile_schedule").await, 0);
    assert_eq!(count(fx.pool(), "ns_profile_store").await, 1);
    let mut expected = input;
    expected["_id"] = json!(stored.ns_id.as_str());
    assert_eq!(to_document(&stored), expected);
    fx.close().await;
}

#[tokio::test]
async fn d24_number_output() {
    let mut doc = profile_p();
    doc["store"]["Synthetic"]["dia"] = json!(6);
    doc["store"]["Synthetic"]["carbs_hr"] = json!("0");
    let (fx, stored) = round_trip(doc).await;
    let rebuilt = to_document(&stored);
    assert_eq!(rebuilt["store"]["Synthetic"]["dia"].as_i64(), Some(6));
    assert_eq!(
        rebuilt["store"]["Synthetic"]["basal"][0]["value"].as_f64(),
        Some(0.8)
    );
    assert_eq!(rebuilt["store"]["Synthetic"]["carbs_hr"], json!("0"));
    fx.close().await;
}

#[test]
fn profile_posted_sanitises_store_name() {
    let mut doc = profile_p();
    doc["defaultProfile"] = json!("<script>x</script>Night");
    doc["note"] = json!("<foo>text</foo>");
    let write = posted(doc);
    assert_eq!(
        write.default_store.as_ref().map(|t| t.as_str()),
        Some("Night")
    );
    assert_eq!(write.extra.as_text(), Some(r#"{"note":"text"}"#));
}

#[test]
fn profile_import_leaves_markup() {
    let mut doc = profile_p();
    import_id(&mut doc, AAAA);
    doc["defaultProfile"] = json!("<b>x</b>");
    let mut seen = HashSet::new();
    let accepted = translate_import(doc, &ctx(), 0, &mut seen).expect("import");
    assert_eq!(
        accepted.write.default_store.as_ref().map(|t| t.as_str()),
        Some("<b>x</b>")
    );
}

#[test]
fn profile_batch_markup_budget_is_per_request() {
    let note = format!("<b>{}", "x".repeat(40 * 1024));
    let mut first = profile_p();
    first["note"] = json!(note);
    let mut second = profile_p();
    second["note"] = json!(note);
    let err = translate_posted_batch(json!([first, second]), instant(T), SITE).expect_err("budget");
    match err {
        ProfileTranslateError::Pipeline(PipelineError::Cap {
            doc: Some(1),
            cap: CapError::MarkupTooLong,
        }) => {}
        other => panic!("expected markup cap on document 1, got {other:?}"),
    }
}

// ---- KD-91: the v1 route has no site display units ----

#[test]
fn kd91_posted_without_units_and_without_site_units_is_400_missing_units() {
    let mut doc = profile_p();
    doc.as_object_mut().expect("object").shift_remove("units");
    let err = translate_posted_batch(json!([doc]), instant(T), None).expect_err("no units");
    assert_eq!(field_at(&err), "[0].units");
    assert!(
        matches!(field_reason(&err), Reason::Missing { field } if field == "units"),
        "{err:?}"
    );
    assert_eq!(v1_status_desc(&err).0, 400);
}

#[test]
fn kd91_posted_empty_units_without_site_units_is_400_missing_units() {
    let mut doc = profile_p();
    doc["units"] = json!("");
    let err = translate_posted_batch(doc, instant(T), None).expect_err("empty units");
    assert!(
        matches!(field_reason(&err), Reason::Missing { field } if field == "units"),
        "{err:?}"
    );
}

#[test]
fn kd91_posted_known_units_need_no_site_units() {
    let writes = translate_posted_batch(profile_p(), instant(T), None).expect("units sent");
    assert_eq!(writes[0].units, GlucoseUnit::MmolL);
}
