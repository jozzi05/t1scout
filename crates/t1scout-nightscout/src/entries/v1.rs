//! v1 entries request body → [`V1EntryDoc`] (pipeline steps 1–7). No HTTP route yet.
//!
//! `date` and `dateString` are not DTO fields: they are `shift_remove`d and passed to [`entry_times`],
//! which alone decides skip/falsy, the `Instant` cast, source choice and offset.

use axum::body::Bytes;
use bson::oid::ObjectId;
use serde::Deserialize;
use serde_json::{Map, Value};
use t1scout_core::text::BoundedText;
use t1scout_core::time::{DocInstant, EpochMillis};

use super::doc::{Sent, V1EntryDoc};
use super::v1_norm::{EntryTimes, entry_times, normalise_entry_id};
use crate::cast::{Bool, Integer, Real, Text};
use crate::pipeline::MAX_V1_WRITE_DOCUMENTS;
use crate::pipeline::caps::check_document;
use crate::pipeline::error::{PipelineError, deserialize_document};
use crate::pipeline::extra::{EXTRA_LIMITS, Extra, ExtraBudget};
use crate::pipeline::field::sent_text;
use crate::pipeline::parse::parse_body;
use crate::pipeline::sanitise::{MarkupBudget, purify_document};

/// Modelled v1 entry fields except `_id`, `sysTime`, `utcOffset`, `date` and `dateString`.
/// Every `Sent` field carries `#[serde(default)]` so a missing key is `Absent`, not `Null`.
#[derive(Debug, Deserialize)]
pub(super) struct V1EntryDto {
    #[serde(default)]
    pub(super) identifier: Sent<Text<1024>>,
    #[serde(default, rename = "type")]
    pub(super) type_text: Sent<Text<1024>>,
    #[serde(default)]
    pub(super) sgv: Sent<Real>,
    #[serde(default)]
    pub(super) mbg: Sent<Real>,
    #[serde(default)]
    pub(super) direction: Sent<Text<1024>>,
    #[serde(default)]
    pub(super) trend: Sent<Integer>,
    #[serde(default, rename = "trendRate")]
    pub(super) trend_rate: Sent<Real>,
    #[serde(default)]
    pub(super) delta: Sent<Real>,
    #[serde(default)]
    pub(super) noise: Sent<Integer>,
    #[serde(default)]
    pub(super) filtered: Sent<Real>,
    #[serde(default)]
    pub(super) unfiltered: Sent<Real>,
    #[serde(default)]
    pub(super) rssi: Sent<Integer>,
    #[serde(default)]
    pub(super) device: Sent<Text<1024>>,
    #[serde(default)]
    pub(super) slope: Sent<Real>,
    #[serde(default)]
    pub(super) intercept: Sent<Real>,
    #[serde(default)]
    pub(super) scale: Sent<Real>,
    #[serde(default, rename = "isCalibration")]
    pub(super) is_calibration: Sent<Bool>,
    /// Trio `id`.
    #[serde(default)]
    pub(super) id: Sent<Text<1024>>,
    #[serde(default)]
    pub(super) app: Sent<Text<1024>>,
    #[serde(default)]
    pub(super) subject: Sent<Text<256>>,
    #[serde(default, rename = "modifiedBy")]
    pub(super) modified_by: Sent<Text<256>>,
    #[serde(default, rename = "isReadOnly")]
    pub(super) is_read_only: Sent<Bool>,
    #[serde(default, rename = "readOnly")]
    pub(super) read_only: Sent<Bool>,
    #[serde(default)]
    pub(super) readonly: Sent<Bool>,
    #[serde(default, rename = "isValid")]
    pub(super) is_valid: Sent<Bool>,
    #[serde(flatten)]
    pub(super) extra: Map<String, Value>,
}

/// Pieces assembled per document before [`TryFrom`] into [`V1EntryDoc`].
struct V1EntryParts {
    dto: V1EntryDto,
    extra: Extra,
    id: Option<ObjectId>,
    copied_identifier: Option<BoundedText<1024>>,
    times: EntryTimes,
    doc: Option<usize>,
}

/// Failure of [`prepare_v1_entries`]. Pipeline errors become a later 400 via `v1_body`.
/// `Join` and `Clock` are 500s, logged at `error` by the route.
#[derive(Debug, thiserror::Error)]
pub(crate) enum PrepareV1Error {
    /// Later 400 via [`PipelineError::v1_body`].
    #[error(transparent)]
    Pipeline(PipelineError),
    /// The blocking task panicked or was cancelled.
    #[error("preparing v1 entries failed")]
    Join(#[source] tokio::task::JoinError),
    /// `Clock::now()` is outside [`DocInstant`].
    #[error("clock instant is outside the supported range")]
    Clock,
}

/// Sync body of steps 1–7. `now` is already a `DocInstant` (the async wrapper converted `Clock::now()`
/// once). 16 MiB body cap stays on the route extractor.
pub(crate) fn prepare_v1_entries_sync(
    bytes: &[u8],
    now: DocInstant,
) -> Result<Vec<V1EntryDoc>, PipelineError> {
    let value = parse_body(bytes)?;
    let mut budget = MarkupBudget::per_request();
    match value {
        Value::Array(docs) => prepare_array(docs, now, &mut budget),
        Value::Object(map) => prepare_single(map, now, &mut budget),
        _ => Err(PipelineError::InvalidPayload { what: "entries" }),
    }
}

/// ONE `spawn_blocking`: owned bytes in, `Vec<V1EntryDoc>` or [`PrepareV1Error`] out. Drops the `Value`.
/// Converts `now` to `DocInstant` **before** spawn. Conversion failure is [`PrepareV1Error::Clock`].
pub(crate) async fn prepare_v1_entries(
    bytes: Bytes,
    now: EpochMillis,
) -> Result<Vec<V1EntryDoc>, PrepareV1Error> {
    let now = DocInstant::new(now.get()).map_err(|_| PrepareV1Error::Clock)?;
    tokio::task::spawn_blocking(move || prepare_v1_entries_sync(&bytes, now))
        .await
        .map_err(PrepareV1Error::Join)?
        .map_err(PrepareV1Error::Pipeline)
}

fn prepare_array(
    docs: Vec<Value>,
    now: DocInstant,
    budget: &mut MarkupBudget,
) -> Result<Vec<V1EntryDoc>, PipelineError> {
    if docs.len() > MAX_V1_WRITE_DOCUMENTS {
        return Err(PipelineError::TooManyDocuments { what: "entries" });
    }
    if docs.iter().any(|doc| !doc.is_object()) {
        return Err(PipelineError::InvalidPayload { what: "entries" });
    }
    let mut out = Vec::with_capacity(docs.len());
    for (i, doc) in docs.into_iter().enumerate() {
        out.push(prepare_one(doc, now, Some(i), budget)?);
    }
    Ok(out)
}

fn prepare_single(
    map: Map<String, Value>,
    now: DocInstant,
    budget: &mut MarkupBudget,
) -> Result<Vec<V1EntryDoc>, PipelineError> {
    // v1-entries-051: a single object without a `date` key stores nothing. `"date": null` and
    // `"date": ""` still have the key.
    if !map.contains_key("date") {
        return Ok(Vec::new());
    }
    Ok(vec![prepare_one(Value::Object(map), now, None, budget)?])
}

/// Per-document order: caps, sanitise, `_id` / copied `identifier`, strip consumed keys, DTO, `entry_times`, convert.
fn prepare_one(
    mut value: Value,
    now: DocInstant,
    doc: Option<usize>,
    budget: &mut MarkupBudget,
) -> Result<V1EntryDoc, PipelineError> {
    check_document(&value).map_err(|cap| PipelineError::Cap { doc, cap })?;
    purify_document(&mut value, budget).map_err(|cap| PipelineError::Cap { doc, cap })?;
    let Value::Object(mut map) = value else {
        return Err(PipelineError::InvalidPayload { what: "entries" });
    };

    let normalised = normalise_entry_id(map.get("_id"), map.get("identifier"), doc)?;
    map.shift_remove("_id");
    // Finding 2: a copied UUID must replace a JS-falsy `identifier` (`0`, `false`, …) that the DTO
    // would otherwise reject or keep. The copied text is already length-checked.
    if normalised.identifier.is_some() {
        map.shift_remove("identifier");
    }

    let date = map.shift_remove("date");
    let date_string = map.shift_remove("dateString");
    map.shift_remove("sysTime");
    map.shift_remove("utcOffset");
    map.shift_remove("srvCreated");
    map.shift_remove("srvModified");

    let mut dto: V1EntryDto = deserialize_document(Value::Object(map), doc)?;
    let extra_map = std::mem::take(&mut dto.extra);
    let extra = Extra::check(extra_map, "", &mut ExtraBudget::new(&EXTRA_LIMITS))
        .map_err(|err| PipelineError::Extra { doc, err })?;
    let times = entry_times(date.as_ref(), date_string.as_ref(), now, doc)?;
    V1EntryDoc::try_from(V1EntryParts {
        dto,
        extra,
        id: normalised.id,
        copied_identifier: normalised.identifier,
        times,
        doc,
    })
}

impl TryFrom<V1EntryParts> for V1EntryDoc {
    type Error = PipelineError;

    fn try_from(parts: V1EntryParts) -> Result<Self, Self::Error> {
        let V1EntryParts {
            dto,
            extra,
            id,
            copied_identifier,
            times,
            doc,
        } = parts;
        let identifier = match copied_identifier {
            Some(text) => Sent::Value(text),
            None => sent_text(dto.identifier, "identifier", doc)?,
        };
        Ok(Self {
            id,
            identifier,
            type_text: sent_text(dto.type_text, "type", doc)?,
            sys_time: times.sys_time,
            date: times.date,
            date_string: times.date_string,
            utc_offset: Sent::Value(times.utc_offset),
            sgv: dto.sgv.map(|v| v.0),
            mbg: dto.mbg.map(|v| v.0),
            direction: sent_text(dto.direction, "direction", doc)?,
            trend: dto.trend.map(|v| v.0),
            trend_rate: dto.trend_rate.map(|v| v.0),
            delta: dto.delta.map(|v| v.0),
            noise: dto.noise.map(|v| v.0),
            filtered: dto.filtered.map(|v| v.0),
            unfiltered: dto.unfiltered.map(|v| v.0),
            rssi: dto.rssi.map(|v| v.0),
            device: sent_text(dto.device, "device", doc)?,
            slope: dto.slope.map(|v| v.0),
            intercept: dto.intercept.map(|v| v.0),
            scale: dto.scale.map(|v| v.0),
            is_calibration: dto.is_calibration.map(|v| v.0),
            client_id: sent_text(dto.id, "id", doc)?,
            app: sent_text(dto.app, "app", doc)?,
            subject: sent_text(dto.subject, "subject", doc)?,
            modified_by: sent_text(dto.modified_by, "modifiedBy", doc)?,
            is_read_only: dto.is_read_only.map(|v| v.0),
            read_only: dto.read_only.map(|v| v.0),
            readonly: dto.readonly.map(|v| v.0),
            is_valid: dto.is_valid.map(|v| v.0),
            extra,
        })
    }
}

#[cfg(test)]
mod tests {
    use axum::body::Bytes;
    use bson::oid::ObjectId;
    use serde::Deserialize;
    use serde_json::json;
    use t1scout_core::number::FiniteF64;
    use t1scout_core::text::BoundedText;
    use t1scout_core::time::{DocInstant, EpochMillis, UtcOffsetMinutes};

    use super::*;
    use crate::cast::CastError;
    use crate::ids::parse_object_id;
    use crate::pipeline::caps::CapError;
    use crate::pipeline::error::{FieldPath, Reason};
    use crate::pipeline::extra::{EXTRA_LIMITS, Extra, ExtraBudget};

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

    /// Pipeline output skeleton: `sys_time` = `now`, `date` Absent, `utc_offset` 0.
    fn blank() -> V1EntryDoc {
        V1EntryDoc {
            id: None,
            identifier: Sent::Absent,
            type_text: Sent::Absent,
            sys_time: now(),
            date: Sent::Absent,
            date_string: Sent::Absent,
            utc_offset: Sent::Value(UtcOffsetMinutes::UTC),
            sgv: Sent::Absent,
            mbg: Sent::Absent,
            direction: Sent::Absent,
            trend: Sent::Absent,
            trend_rate: Sent::Absent,
            delta: Sent::Absent,
            noise: Sent::Absent,
            filtered: Sent::Absent,
            unfiltered: Sent::Absent,
            rssi: Sent::Absent,
            device: Sent::Absent,
            slope: Sent::Absent,
            intercept: Sent::Absent,
            scale: Sent::Absent,
            is_calibration: Sent::Absent,
            client_id: Sent::Absent,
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

    fn dated() -> V1EntryDoc {
        V1EntryDoc {
            sys_time: at(T),
            date: Sent::Value(at(T)),
            ..blank()
        }
    }

    fn prep(body: &str) -> Result<Vec<V1EntryDoc>, PipelineError> {
        prepare_v1_entries_sync(body.as_bytes(), now())
    }

    fn prep_ok(body: &str) -> Vec<V1EntryDoc> {
        prep(body).expect("prep")
    }

    fn one(body: &str) -> V1EntryDoc {
        let docs = prep_ok(body);
        assert_eq!(docs.len(), 1);
        docs.into_iter().next().expect("one document")
    }

    fn prep_err(body: &str) -> PipelineError {
        prep(body).expect_err("prep should fail")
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
        assert!(!err.to_string().contains(sent), "{err} contains {sent}");
        let body = v1_json(err);
        assert!(!body.contains(sent), "{body} contains {sent}");
    }

    fn nested_objects(n: usize, leaf: &str) -> String {
        format!("{}{leaf}{}", "{\"a\":".repeat(n - 1), "}".repeat(n - 1))
    }

    // --- shape / 051 ---

    #[test]
    fn r1_empty_array_is_empty() {
        assert_eq!(prep_ok("[]"), Vec::<V1EntryDoc>::new());
    }

    #[test]
    fn r2_empty_body_is_051() {
        assert_eq!(
            prepare_v1_entries_sync(b"", now()).expect("empty body"),
            Vec::<V1EntryDoc>::new()
        );
    }

    #[test]
    fn r3_single_object_without_date_is_051() {
        assert_eq!(
            prep_ok(r#"{"type":"sgv","sgv":120}"#),
            Vec::<V1EntryDoc>::new()
        );
    }

    #[test]
    fn r3b_empty_date_string_is_not_051() {
        let got = one(r#"{"date":"","sgv":1}"#);
        assert_eq!(
            got,
            V1EntryDoc {
                sgv: Sent::Value(num(1.0)),
                ..blank()
            }
        );
    }

    #[test]
    fn r4_date_null_is_processed() {
        let got = one(r#"{"date":null,"type":"sgv","sgv":1}"#);
        assert_eq!(
            got,
            V1EntryDoc {
                type_text: Sent::Value(txt("sgv")),
                date: Sent::Null,
                sgv: Sent::Value(num(1.0)),
                ..blank()
            }
        );
    }

    #[test]
    fn r5_array_without_date_is_processed() {
        let got = one(r#"[{"sgv":1}]"#);
        assert_eq!(
            got,
            V1EntryDoc {
                sgv: Sent::Value(num(1.0)),
                ..blank()
            }
        );
    }

    #[test]
    fn r6_exactly_10000_empty_objects() {
        let body = format!("[{}]", vec!["{}"; 10_000].join(","));
        let docs = prep_ok(&body);
        assert_eq!(docs.len(), 10_000);
        assert_eq!(docs[0], blank());
        assert_eq!(docs[9_999], blank());
    }

    #[test]
    fn r7_10001_documents_too_many() {
        let body = format!("[{}]", vec!["{}"; 10_001].join(","));
        assert_eq!(
            prep_err(&body),
            PipelineError::TooManyDocuments { what: "entries" }
        );
    }

    #[test]
    fn r8_scalar_five_is_syntax() {
        assert_eq!(prep_err("5"), PipelineError::Syntax { line: 1, column: 1 });
    }

    #[test]
    fn r8b_scalar_string_is_syntax() {
        assert_eq!(
            prep_err(r#""x""#),
            PipelineError::Syntax { line: 1, column: 1 }
        );
    }

    #[test]
    fn r9_non_object_array_element_is_invalid_payload() {
        let body = format!(r#"[{{"date":{T}}},1]"#);
        assert_eq!(
            prep_err(&body),
            PipelineError::InvalidPayload { what: "entries" }
        );
    }

    #[test]
    fn r9b_null_array_element_is_invalid_payload() {
        assert_eq!(
            prep_err("[null]"),
            PipelineError::InvalidPayload { what: "entries" }
        );
    }

    #[test]
    fn r9c_array_array_element_is_invalid_payload() {
        assert_eq!(
            prep_err("[[]]"),
            PipelineError::InvalidPayload { what: "entries" }
        );
    }

    #[test]
    fn r10_two_docs_keep_request_order() {
        let body = format!(r#"[{{"date":{T},"sgv":1}},{{"date":{T},"sgv":2}}]"#);
        let docs = prep_ok(&body);
        assert_eq!(
            docs,
            vec![
                V1EntryDoc {
                    sgv: Sent::Value(num(1.0)),
                    ..dated()
                },
                V1EntryDoc {
                    sgv: Sent::Value(num(2.0)),
                    ..dated()
                },
            ]
        );
    }

    #[test]
    fn r11_depth_33_single_object() {
        let body = nested_objects(33, "{}");
        assert_eq!(
            prep_err(&body),
            PipelineError::Cap {
                doc: None,
                cap: CapError::TooDeep
            }
        );
    }

    #[test]
    fn r12_depth_33_array_index_1() {
        let body = format!("[{{}}, {}]", nested_objects(33, "{}"));
        assert_eq!(
            prep_err(&body),
            PipelineError::Cap {
                doc: Some(1),
                cap: CapError::TooDeep
            }
        );
    }

    // --- dates wired through prep ---

    #[test]
    fn r14_juggluco_datestring_through_prep() {
        let body = format!(
            r#"{{"date":{T},"dateString":"2026-01-15T10:00:00.000+02:00","type":"sgv","sgv":120}}"#
        );
        let got = one(&body);
        assert_eq!(
            got,
            V1EntryDoc {
                type_text: Sent::Value(txt("sgv")),
                sys_time: at(T),
                date: Sent::Value(at(T)),
                date_string: Sent::Value(at(T)),
                utc_offset: Sent::Value(UtcOffsetMinutes::new(120).expect("offset")),
                sgv: Sent::Value(num(120.0)),
                ..blank()
            }
        );
    }

    #[test]
    fn r18_date_only_through_prep() {
        let body = format!(r#"{{"date":{T}}}"#);
        assert_eq!(one(&body), dated());
    }

    #[test]
    fn r40_client_systime_utcoffset_srv_are_stripped() {
        let body = format!(
            r#"{{"date":{T},"sysTime":"nope","utcOffset":"bad","srvCreated":"x","srvModified":true}}"#
        );
        let got = one(&body);
        assert_eq!(got, dated());
        assert_eq!(got.extra.as_text(), None);
    }

    #[test]
    fn r41_client_mills_stays_in_extra() {
        let body = format!(r#"{{"date":{T},"mills":{T}}}"#);
        let got = one(&body);
        assert_eq!(
            got,
            V1EntryDoc {
                extra: extra(json!({"mills": T})),
                ..dated()
            }
        );
    }

    #[test]
    fn r41b_date_and_datestring_never_in_extra() {
        let body = format!(r#"{{"date":{T},"dateString":"2026-01-15T08:00:00.000Z","sgv":1}}"#);
        let got = one(&body);
        assert_eq!(
            got,
            V1EntryDoc {
                date_string: Sent::Value(at(T)),
                sgv: Sent::Value(num(1.0)),
                ..dated()
            }
        );
        assert_eq!(got.extra.as_text(), None);
    }

    // --- _id / identifier / type ---

    #[test]
    fn r42_lowercase_hex_id_through_prep() {
        let body = format!(r#"{{"date":{T},"_id":"{HEX}"}}"#);
        let got = one(&body);
        assert_eq!(
            got,
            V1EntryDoc {
                id: Some(oid(HEX)),
                ..dated()
            }
        );
        assert_eq!(got.extra.as_text(), None);
    }

    #[test]
    fn r45_oid_with_extra_key_dropped() {
        let body = format!(r#"{{"date":{T},"_id":{{"$oid":"{HEX}","x":1}}}}"#);
        let got = one(&body);
        assert_eq!(got, dated());
        assert_eq!(got.id, None);
        assert_eq!(got.extra.as_text(), None);
    }

    #[test]
    fn r45b_oid_nope_dropped() {
        let body = format!(r#"{{"date":{T},"_id":{{"$oid":"nope"}}}}"#);
        let got = one(&body);
        assert_eq!(got, dated());
        assert_eq!(got.extra.as_text(), None);
    }

    #[test]
    fn r45c_id_null_dropped() {
        let body = format!(r#"{{"date":{T},"_id":null}}"#);
        let got = one(&body);
        assert_eq!(got, dated());
        assert_eq!(got.extra.as_text(), None);
    }

    #[test]
    fn r45d_id_empty_dropped() {
        let body = format!(r#"{{"date":{T},"_id":""}}"#);
        let got = one(&body);
        assert_eq!(got, dated());
        assert_eq!(got.extra.as_text(), None);
    }

    #[test]
    fn r45e_id_number_dropped() {
        let body = format!(r#"{{"date":{T},"_id":1}}"#);
        let got = one(&body);
        assert_eq!(got, dated());
        assert_eq!(got.extra.as_text(), None);
    }

    #[test]
    fn r45f_id_true_dropped() {
        let body = format!(r#"{{"date":{T},"_id":true}}"#);
        let got = one(&body);
        assert_eq!(got, dated());
        assert_eq!(got.extra.as_text(), None);
    }

    #[test]
    fn r45g_id_object_dropped() {
        let body = format!(r#"{{"date":{T},"_id":{{}}}}"#);
        let got = one(&body);
        assert_eq!(got, dated());
        assert_eq!(got.extra.as_text(), None);
    }

    #[test]
    fn r46_uuid_id_and_identifier_zero_copies_uuid() {
        let body = format!(r#"{{"date":{T},"_id":"{UUID}","identifier":0}}"#);
        let got = one(&body);
        assert_eq!(
            got,
            V1EntryDoc {
                identifier: Sent::Value(txt(UUID)),
                ..dated()
            }
        );
        assert_eq!(got.extra.as_text(), None);
    }

    #[test]
    fn r46b_uuid_id_keeps_truthy_identifier() {
        let body = format!(r#"{{"date":{T},"_id":"{UUID}","identifier":"kept"}}"#);
        let got = one(&body);
        assert_eq!(
            got,
            V1EntryDoc {
                identifier: Sent::Value(txt("kept")),
                ..dated()
            }
        );
        assert_eq!(got.id, None);
        assert_eq!(got.extra.as_text(), None);
    }

    #[test]
    fn r46c_uuid_id_without_identifier_copies_uuid() {
        let body = format!(r#"{{"date":{T},"_id":"{UUID}"}}"#);
        let got = one(&body);
        assert_eq!(
            got,
            V1EntryDoc {
                identifier: Sent::Value(txt(UUID)),
                ..dated()
            }
        );
        assert_eq!(got.id, None);
        assert_eq!(got.extra.as_text(), None);
    }

    #[test]
    fn r50_type_number_is_400() {
        let body = format!(r#"{{"date":{T},"type":1}}"#);
        let err = prep_err(&body);
        assert_field(&err, "type", "bad value in field type: expected text", "1");
    }

    #[test]
    fn r50b_type_true_is_400() {
        let body = format!(r#"{{"date":{T},"type":true}}"#);
        let err = prep_err(&body);
        assert_field(
            &err,
            "type",
            "bad value in field type: expected text",
            "true",
        );
    }

    #[test]
    fn r50c_type_array_is_400() {
        let body = format!(r#"{{"date":{T},"type":[]}}"#);
        let err = prep_err(&body);
        assert_field(&err, "type", "bad value in field type: expected text", "[]");
    }

    #[test]
    fn r50d_type_object_is_400() {
        let body = format!(r#"{{"date":{T},"type":{{}}}}"#);
        let err = prep_err(&body);
        assert_field(&err, "type", "bad value in field type: expected text", "{}");
    }

    #[test]
    fn r50e_array_bad_type_names_index() {
        let body = format!(r#"[{{"date":{T},"type":"sgv"}},{{"date":{T},"type":424242}}]"#);
        let err = prep_err(&body);
        assert_field(
            &err,
            "[1].type",
            "bad value in field [1].type: expected text",
            "424242",
        );
    }

    #[test]
    fn r51_type_null_accepted() {
        let body = format!(r#"{{"date":{T},"type":null}}"#);
        assert_eq!(
            one(&body),
            V1EntryDoc {
                type_text: Sent::Null,
                ..dated()
            }
        );
    }

    #[test]
    fn r51b_type_missing_accepted() {
        let body = format!(r#"{{"date":{T}}}"#);
        let got = one(&body);
        assert_eq!(got.type_text, Sent::Absent);
        assert_eq!(got, dated());
    }

    #[test]
    fn r51c_type_empty_kept_untyped() {
        let body = format!(r#"{{"date":{T},"type":""}}"#);
        let got = one(&body);
        assert_eq!(
            got,
            V1EntryDoc {
                type_text: Sent::Value(txt("")),
                ..dated()
            }
        );
        assert_eq!(got.key_type(), None);
    }

    #[test]
    fn r51d_type_sgv_accepted() {
        let body = format!(r#"{{"date":{T},"type":"sgv"}}"#);
        let got = one(&body);
        assert_eq!(
            got,
            V1EntryDoc {
                type_text: Sent::Value(txt("sgv")),
                ..dated()
            }
        );
        assert_eq!(got.key_type(), Some("sgv"));
    }

    // --- casts / caps ---

    #[test]
    fn r52_sgv_number() {
        let body = format!(r#"{{"date":{T},"sgv":120}}"#);
        assert_eq!(
            one(&body),
            V1EntryDoc {
                sgv: Sent::Value(num(120.0)),
                ..dated()
            }
        );
    }

    #[test]
    fn r52b_sgv_numeric_string() {
        let body = format!(r#"{{"date":{T},"sgv":"120"}}"#);
        assert_eq!(
            one(&body),
            V1EntryDoc {
                sgv: Sent::Value(num(120.0)),
                ..dated()
            }
        );
    }

    #[test]
    fn r53_sgv_nan_string() {
        let body = format!(r#"{{"date":{T},"sgv":"NaN"}}"#);
        let err = prep_err(&body);
        assert_field(
            &err,
            "sgv",
            "bad value in field sgv: expected a number",
            "NaN",
        );
    }

    #[test]
    fn r53b_sgv_infinity_string() {
        let body = format!(r#"{{"date":{T},"sgv":"Infinity"}}"#);
        let err = prep_err(&body);
        assert_field(
            &err,
            "sgv",
            "bad value in field sgv: expected a number",
            "Infinity",
        );
    }

    #[test]
    fn r53c_sgv_hex_string() {
        let body = format!(r#"{{"date":{T},"sgv":"0x10"}}"#);
        let err = prep_err(&body);
        assert_field(
            &err,
            "sgv",
            "bad value in field sgv: expected a number",
            "0x10",
        );
    }

    #[test]
    fn r54_sgv_1e400_is_syntax() {
        assert_eq!(
            prep_err(r#"{"sgv":1e400}"#),
            PipelineError::Syntax {
                line: 1,
                column: 12
            }
        );
    }

    #[test]
    fn r55_noise_fraction_is_400() {
        let body = format!(r#"{{"date":{T},"noise":1.5}}"#);
        let err = prep_err(&body);
        assert_field(
            &err,
            "noise",
            "bad value in field noise: expected a whole number",
            "1.5",
        );
    }

    #[test]
    fn r56_device_1025_chars() {
        let device = "d".repeat(1025);
        let body = format!(r#"{{"date":{T},"device":"{device}"}}"#);
        let err = prep_err(&body);
        assert_field(
            &err,
            "device",
            "bad value in field device: text is longer than 1024 characters",
            &device,
        );
    }

    #[test]
    fn r57_subject_257_chars() {
        let subject = "s".repeat(257);
        let body = format!(r#"{{"date":{T},"subject":"{subject}"}}"#);
        let err = prep_err(&body);
        assert_field(
            &err,
            "subject",
            "bad value in field subject: text is longer than 256 characters",
            &subject,
        );
    }

    #[test]
    fn r58_iscalibration_string_true() {
        let body = format!(r#"{{"date":{T},"isCalibration":"true"}}"#);
        let err = prep_err(&body);
        assert_field(
            &err,
            "isCalibration",
            "bad value in field isCalibration: expected a boolean",
            "true",
        );
    }

    #[test]
    fn r59_sgv_null() {
        let body = format!(r#"{{"date":{T},"sgv":null}}"#);
        assert_eq!(
            one(&body),
            V1EntryDoc {
                sgv: Sent::Null,
                ..dated()
            }
        );
    }

    #[test]
    fn r59b_sgv_missing() {
        let body = format!(r#"{{"date":{T}}}"#);
        let got = one(&body);
        assert_eq!(got.sgv, Sent::Absent);
        assert_eq!(got, dated());
    }

    #[test]
    fn r59c_empty_object_dto_every_sent_absent() {
        let dto = V1EntryDto::deserialize(&json!({})).expect("empty dto");
        assert_eq!(dto.identifier, Sent::Absent);
        assert_eq!(dto.type_text, Sent::Absent);
        assert_eq!(dto.sgv, Sent::Absent);
        assert_eq!(dto.mbg, Sent::Absent);
        assert_eq!(dto.direction, Sent::Absent);
        assert_eq!(dto.trend, Sent::Absent);
        assert_eq!(dto.trend_rate, Sent::Absent);
        assert_eq!(dto.delta, Sent::Absent);
        assert_eq!(dto.noise, Sent::Absent);
        assert_eq!(dto.filtered, Sent::Absent);
        assert_eq!(dto.unfiltered, Sent::Absent);
        assert_eq!(dto.rssi, Sent::Absent);
        assert_eq!(dto.device, Sent::Absent);
        assert_eq!(dto.slope, Sent::Absent);
        assert_eq!(dto.intercept, Sent::Absent);
        assert_eq!(dto.scale, Sent::Absent);
        assert_eq!(dto.is_calibration, Sent::Absent);
        assert_eq!(dto.id, Sent::Absent);
        assert_eq!(dto.app, Sent::Absent);
        assert_eq!(dto.subject, Sent::Absent);
        assert_eq!(dto.modified_by, Sent::Absent);
        assert_eq!(dto.is_read_only, Sent::Absent);
        assert_eq!(dto.read_only, Sent::Absent);
        assert_eq!(dto.readonly, Sent::Absent);
        assert_eq!(dto.is_valid, Sent::Absent);
        assert!(dto.extra.is_empty());
    }

    #[test]
    fn r60_unknown_and_loop_keys_kept_in_extra() {
        let body = format!(
            r#"{{"date":{T},"z":1,"sgv":120,"condition":"x","isBackfill":true,"receivedTime":9,"type":"sgv"}}"#
        );
        let got = one(&body);
        assert_eq!(
            got,
            V1EntryDoc {
                type_text: Sent::Value(txt("sgv")),
                sgv: Sent::Value(num(120.0)),
                extra: extra(json!({
                    "z": 1,
                    "condition": "x",
                    "isBackfill": true,
                    "receivedTime": 9
                })),
                ..dated()
            }
        );
        assert_eq!(
            got.extra.as_text(),
            Some(r#"{"z":1,"condition":"x","isBackfill":true,"receivedTime":9}"#)
        );
    }

    #[test]
    fn r61_unknown_field_129_kib() {
        let payload = "x".repeat(129 * 1024);
        let body = format!(r#"[{{"date":{T},"z":"{payload}"}}]"#);
        let err = prep_err(&body);
        assert_eq!(
            err,
            PipelineError::Extra {
                doc: Some(0),
                err: crate::pipeline::extra::ExtraError::LevelTooLarge {
                    level: "the document".to_owned(),
                    max: 131_072
                }
            }
        );
        let text = err.to_string();
        assert!(text.contains("document [0]"), "{text}");
        assert!(!text.contains(&payload), "error echoed the unknown field");
    }

    #[test]
    fn r62_distinctive_bad_value_never_echoed() {
        let body = format!(r#"{{"date":{T},"sgv":"secret-sgv-xyz"}}"#);
        let err = prep_err(&body);
        assert_field(
            &err,
            "sgv",
            "bad value in field sgv: expected a number",
            "secret-sgv-xyz",
        );
        assert_eq!(
            err,
            PipelineError::Field {
                path: FieldPath::At("sgv".to_owned()),
                reason: Reason::Cast(CastError::NotANumber)
            }
        );
    }

    // --- async ---

    #[tokio::test]
    async fn r63_async_matches_sync() {
        let body = format!(r#"{{"date":{T},"type":"sgv","sgv":120}}"#);
        let sync = prepare_v1_entries_sync(body.as_bytes(), now()).expect("sync");
        let prepared = prepare_v1_entries(Bytes::from(body), EpochMillis::new(T + 1000))
            .await
            .expect("async");
        assert_eq!(prepared, sync);
        assert_eq!(
            prepared,
            vec![V1EntryDoc {
                type_text: Sent::Value(txt("sgv")),
                sgv: Sent::Value(num(120.0)),
                ..dated()
            }]
        );
    }

    #[tokio::test]
    async fn r63_clock_outside_doc_instant_is_clock_error() {
        let err = prepare_v1_entries(Bytes::from_static(b"[]"), EpochMillis::new(i64::MAX))
            .await
            .expect_err("clock");
        match err {
            PrepareV1Error::Clock => {}
            PrepareV1Error::Pipeline(_) | PrepareV1Error::Join(_) => {
                panic!("expected Clock, got {err:?}")
            }
        }
    }

    #[test]
    fn entries_prepare_sanitises_device() {
        let body = format!(r#"{{"date":{T},"device":"<script>alert(1)</script>safe"}}"#);
        let got = one(&body);
        assert_eq!(got.device, Sent::Value(txt("safe")));
    }

    #[test]
    fn entries_prepare_plain_device_unchanged() {
        let body = format!(r#"{{"date":{T},"device":"a & b"}}"#);
        let got = one(&body);
        assert_eq!(got.device, Sent::Value(txt("a & b")));
    }

    #[test]
    fn entries_prepare_markup_budget_400() {
        let device = format!("<b>{}", "x".repeat(64 * 1024));
        let body = format!(r#"{{"date":{T},"device":"{device}"}}"#);
        assert_eq!(
            prep_err(&body),
            PipelineError::Cap {
                doc: None,
                cap: CapError::MarkupTooLong
            }
        );
    }

    #[test]
    fn entries_batch_markup_budget_is_per_request() {
        let note = format!("<b>{}", "x".repeat(40 * 1024));
        let body = format!(r#"[{{"date":{T},"note":"{note}"}},{{"date":{T},"note":"{note}"}}]"#);
        assert_eq!(
            prep_err(&body),
            PipelineError::Cap {
                doc: Some(1),
                cap: CapError::MarkupTooLong
            }
        );
    }
}
