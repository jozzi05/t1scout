//! v1 treatments request body → [`V1TreatmentDoc`] (pipeline steps 1–7). No HTTP route yet.
//!
//! POST takes one object or an array and may split a preBolus parent. PUT takes one object, never
//! splits, and keeps carbs on the parent.

use axum::body::Bytes;
use bson::oid::ObjectId;
use serde::Deserialize;
use serde_json::{Map, Value};
use t1scout_core::glucose::GlucoseUnit;
use t1scout_core::text::BoundedText;
use t1scout_core::time::{DocInstant, EpochMillis};

use super::doc::{Dedup, V1TreatmentDoc};
use super::v1_norm::{
    TreatmentTimes, announcement_flag, drop_cast_zero, drop_empty_fields, pin_glucose, pin_targets,
    split_pre_bolus, treatment_times,
};
use crate::cast::{Bool, CastError, Integer, Real, Text};
use crate::doc::Sent;
use crate::ids::{SentId, V1Id};
use crate::pipeline::MAX_V1_WRITE_DOCUMENTS;
use crate::pipeline::caps::check_document;
use crate::pipeline::error::{PipelineError, Reason, deserialize_document};
use crate::pipeline::extra::{EXTRA_LIMITS, Extra, ExtraBudget};
use crate::pipeline::field::{V1WriteCtx, field_at, field_invalid, sent_text};
use crate::pipeline::parse::parse_body;
use crate::pipeline::sanitise::{MarkupBudget, purify_document};

const _: () = assert!(2 * MAX_V1_WRITE_DOCUMENTS <= t1scout_core::treatments::MAX_WRITE_TREATMENTS);

/// Modelled v1 treatment fields except `_id`, `created_at`, `eventTime`, `utcOffset`, `date`,
/// `srvCreated` and `srvModified`. Every `Sent` field carries `#[serde(default)]`.
#[derive(Debug, Deserialize)]
struct V1TreatmentDto {
    #[serde(default)]
    identifier: Sent<Text<1024>>,
    #[serde(default, rename = "eventType")]
    event_type: Sent<Text<1024>>,
    #[serde(default)]
    carbs: Sent<Real>,
    #[serde(default)]
    insulin: Sent<Real>,
    #[serde(default)]
    percent: Sent<Real>,
    #[serde(default)]
    relative: Sent<Real>,
    #[serde(default)]
    duration: Sent<Real>,
    #[serde(default)]
    absolute: Sent<Real>,
    #[serde(default)]
    glucose: Sent<Real>,
    #[serde(default, rename = "targetTop")]
    target_top: Sent<Real>,
    #[serde(default, rename = "targetBottom")]
    target_bottom: Sent<Real>,
    #[serde(default, rename = "preBolus")]
    pre_bolus: Sent<Real>,
    #[serde(default)]
    notes: Sent<Text<16384>>,
    #[serde(default)]
    fat: Sent<Real>,
    #[serde(default)]
    protein: Sent<Real>,
    #[serde(default)]
    rate: Sent<Real>,
    #[serde(default, rename = "enteredBy")]
    entered_by: Sent<Text<1024>>,
    #[serde(default, rename = "glucoseType")]
    glucose_type: Sent<Text<1024>>,
    #[serde(default)]
    units: Sent<Text<1024>>,
    #[serde(default)]
    profile: Sent<Text<256>>,
    #[serde(default, rename = "syncIdentifier")]
    sync_identifier: Sent<Text<1024>>,
    /// Trio `id`.
    #[serde(default)]
    id: Sent<Text<1024>>,
    #[serde(default)]
    uuid: Sent<Text<1024>>,
    #[serde(default, rename = "NSCLIENT_ID")]
    nsclient_id: Sent<Text<1024>>,
    #[serde(default, rename = "pumpId")]
    pump_id: Sent<Integer>,
    #[serde(default, rename = "pumpSerial")]
    pump_serial: Sent<Text<1024>>,
    #[serde(default, rename = "pumpType")]
    pump_type: Sent<Text<1024>>,
    #[serde(default, rename = "profilePlugin")]
    profile_plugin: Sent<Text<1024>>,
    #[serde(default, rename = "isAnnouncement")]
    is_announcement: Sent<Bool>,
    #[serde(default)]
    app: Sent<Text<1024>>,
    #[serde(default)]
    subject: Sent<Text<256>>,
    #[serde(default, rename = "modifiedBy")]
    modified_by: Sent<Text<256>>,
    #[serde(default, rename = "isReadOnly")]
    is_read_only: Sent<Bool>,
    #[serde(default, rename = "readOnly")]
    read_only: Sent<Bool>,
    #[serde(default)]
    readonly: Sent<Bool>,
    #[serde(default, rename = "isValid")]
    is_valid: Sent<Bool>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

struct V1TreatmentParts {
    dto: V1TreatmentDto,
    extra: Extra,
    id: Option<ObjectId>,
    identifier: Sent<BoundedText<1024>>,
    times: TreatmentTimes,
    site_units: GlucoseUnit,
    doc: Option<usize>,
}

/// Failure of the v1 treatments prepare functions. Pipeline errors become a later 400 via `v1_body`.
/// `DedupFieldType`, `Join` and `Clock` are 500s, logged at `error` by the route.
#[derive(Debug, thiserror::Error)]
pub(crate) enum PrepareV1TreatmentsError {
    /// Later 400 via [`PipelineError::v1_body`] (v1-query-110 for Field / Cap / Extra).
    #[error(transparent)]
    Pipeline(#[from] PipelineError),
    /// v1-treatments-030: `identifier` or `eventType` present, not JSON string, not JSON null.
    /// Later 500 `Mongo Error`. `field` is `"identifier"` or `"eventType"`; `doc` is the array index.
    #[error("treatment {field} must be a string")]
    DedupFieldType {
        field: &'static str,
        doc: Option<usize>,
    },
    /// The blocking task panicked or was cancelled.
    #[error("preparing v1 treatments failed")]
    Join(#[source] tokio::task::JoinError),
    /// `Clock::now()` is outside [`DocInstant`].
    #[error("clock instant is outside the supported range")]
    Clock,
}

/// Sync POST body of steps 1–7. `now` is already a `DocInstant`. 16 MiB stays on the later route.
pub(crate) fn prepare_v1_treatments_post_sync(
    bytes: &[u8],
    ctx: V1WriteCtx,
) -> Result<Vec<V1TreatmentDoc>, PrepareV1TreatmentsError> {
    let (docs, array) = post_documents(parsed_object_or_array(parse_body(bytes)?)?)?;
    convert_batch(docs, ctx, Mode::Post { array })
}

/// Sync PUT: one object. An array answers `Field` / `Invalid`. Never splits.
pub(crate) fn prepare_v1_treatment_put_sync(
    bytes: &[u8],
    ctx: V1WriteCtx,
) -> Result<V1TreatmentDoc, PrepareV1TreatmentsError> {
    let docs = match parsed_object_or_array(parse_body(bytes)?)? {
        Value::Object(map) => vec![Value::Object(map)],
        Value::Array(_) => return Err(field_invalid(None, "").into()),
        _ => {
            return Err(PipelineError::InvalidPayload { what: "treatments" }.into());
        }
    };
    let mut prepared = convert_batch(docs, ctx, Mode::Put)?;
    prepared.pop().ok_or_else(|| field_invalid(None, "").into())
}

/// ONE `spawn_blocking`. Converts `now` to `DocInstant` **before** spawn.
pub(crate) async fn prepare_v1_treatments_post(
    bytes: Bytes,
    now: EpochMillis,
    site_units: GlucoseUnit,
) -> Result<Vec<V1TreatmentDoc>, PrepareV1TreatmentsError> {
    let ctx = write_ctx(now, site_units)?;
    tokio::task::spawn_blocking(move || prepare_v1_treatments_post_sync(&bytes, ctx))
        .await
        .map_err(PrepareV1TreatmentsError::Join)?
}

pub(crate) async fn prepare_v1_treatment_put(
    bytes: Bytes,
    now: EpochMillis,
    site_units: GlucoseUnit,
) -> Result<V1TreatmentDoc, PrepareV1TreatmentsError> {
    let ctx = write_ctx(now, site_units)?;
    tokio::task::spawn_blocking(move || prepare_v1_treatment_put_sync(&bytes, ctx))
        .await
        .map_err(PrepareV1TreatmentsError::Join)?
}

fn write_ctx(
    now: EpochMillis,
    site_units: GlucoseUnit,
) -> Result<V1WriteCtx, PrepareV1TreatmentsError> {
    let now = DocInstant::new(now.get()).map_err(|_| PrepareV1TreatmentsError::Clock)?;
    Ok(V1WriteCtx { now, site_units })
}

/// `parse_body` already rejects a scalar or whitespace-only body at its real JSON position, so the
/// remaining value is an object or an array. Same unreachable shape as entries and profile.
fn parsed_object_or_array(value: Value) -> Result<Value, PipelineError> {
    match value {
        Value::Object(_) | Value::Array(_) => Ok(value),
        _ => Err(PipelineError::InvalidPayload { what: "treatments" }),
    }
}

fn post_documents(value: Value) -> Result<(Vec<Value>, bool), PrepareV1TreatmentsError> {
    match value {
        Value::Object(map) => Ok((vec![Value::Object(map)], false)),
        Value::Array(docs) => {
            if docs.len() > MAX_V1_WRITE_DOCUMENTS {
                return Err(PipelineError::TooManyDocuments { what: "treatments" }.into());
            }
            Ok((docs, true))
        }
        _ => Err(PipelineError::InvalidPayload { what: "treatments" }.into()),
    }
}

/// POST splits a preBolus parent; PUT never splits. A POST array uses `[i]` even when it holds one
/// element. A single object has no index.
#[derive(Clone, Copy)]
enum Mode {
    Post { array: bool },
    Put,
}

impl Mode {
    fn split(self) -> bool {
        matches!(self, Self::Post { .. })
    }

    fn doc_index(self, i: usize) -> Option<usize> {
        match self {
            Self::Post { array: true } => Some(i),
            Self::Post { array: false } | Self::Put => None,
        }
    }
}

/// First loop: object, caps, sanitise for every document. Second loop: 030. Then conversion. POST then splits.
fn convert_batch(
    mut docs: Vec<Value>,
    ctx: V1WriteCtx,
    mode: Mode,
) -> Result<Vec<V1TreatmentDoc>, PrepareV1TreatmentsError> {
    let mut budget = MarkupBudget::per_request();
    for (i, doc) in docs.iter_mut().enumerate() {
        pass_caps_purify(doc, mode.doc_index(i), &mut budget)?;
    }
    for (i, doc) in docs.iter().enumerate() {
        pass_dedup(doc, mode.doc_index(i))?;
    }
    let mut out = Vec::with_capacity(docs.len());
    for (i, doc) in docs.into_iter().enumerate() {
        let prepared = convert_one(doc, ctx, mode.doc_index(i))?;
        if mode.split() {
            out.extend(split_pre_bolus(prepared, mode.doc_index(i))?);
        } else {
            out.push(prepared);
        }
    }
    Ok(out)
}

/// Not an object → invalid; then caps; then sanitise with the body budget.
fn pass_caps_purify(
    value: &mut Value,
    doc: Option<usize>,
    budget: &mut MarkupBudget,
) -> Result<(), PrepareV1TreatmentsError> {
    if !value.is_object() {
        return Err(field_invalid(doc, "").into());
    }
    check_document(value).map_err(|cap| PipelineError::Cap { doc, cap })?;
    purify_document(value, budget).map_err(|cap| PipelineError::Cap { doc, cap })?;
    Ok(())
}

/// 030 on purified `identifier` and `eventType`.
fn pass_dedup(value: &Value, doc: Option<usize>) -> Result<(), PrepareV1TreatmentsError> {
    let Some(map) = value.as_object() else {
        return Err(field_invalid(doc, "").into());
    };
    dedup_field_type(map, "identifier", doc)?;
    dedup_field_type(map, "eventType", doc)?;
    Ok(())
}

fn dedup_field_type(
    map: &Map<String, Value>,
    field: &'static str,
    doc: Option<usize>,
) -> Result<(), PrepareV1TreatmentsError> {
    match map.get(field) {
        None | Some(Value::Null | Value::String(_)) => Ok(()),
        Some(_) => Err(PrepareV1TreatmentsError::DedupFieldType { field, doc }),
    }
}

fn convert_one(
    value: Value,
    ctx: V1WriteCtx,
    doc: Option<usize>,
) -> Result<V1TreatmentDoc, PrepareV1TreatmentsError> {
    let Value::Object(mut map) = value else {
        return Err(field_invalid(doc, "").into());
    };

    let sent_id = SentId::from_json(map.shift_remove("_id"));
    let created_at = map.shift_remove("created_at");
    let event_time = map.shift_remove("eventTime");
    let date = map.shift_remove("date");
    map.shift_remove("utcOffset");
    map.shift_remove("srvCreated");
    map.shift_remove("srvModified");

    drop_empty_fields(&mut map);

    let mut dto: V1TreatmentDto = deserialize_document(Value::Object(map), doc)?;
    let extra_map = std::mem::take(&mut dto.extra);
    let extra = Extra::check(extra_map, "", &mut ExtraBudget::new(&EXTRA_LIMITS))
        .map_err(|err| PipelineError::Extra { doc, err })?;

    let mut identifier = sent_text(std::mem::take(&mut dto.identifier), "identifier", doc)?;
    let id = V1Id::from_sent(sent_id, &mut identifier)
        .map_err(|_| field_at(doc, "_id", Reason::Cast(CastError::TooLong { max: 1024 })))?;

    let times = treatment_times(created_at.as_ref(), event_time.as_ref(), date, ctx.now, doc)?;

    V1TreatmentDoc::try_from(V1TreatmentParts {
        dto,
        extra,
        id,
        identifier,
        times,
        site_units: ctx.site_units,
        doc,
    })
    .map_err(Into::into)
}

impl TryFrom<V1TreatmentParts> for V1TreatmentDoc {
    type Error = PipelineError;

    fn try_from(parts: V1TreatmentParts) -> Result<Self, Self::Error> {
        let V1TreatmentParts {
            dto,
            extra,
            id,
            identifier,
            times,
            site_units,
            doc,
        } = parts;

        let carbs = drop_cast_zero(dto.carbs.into_option().map(|r| r.0));
        let insulin = drop_cast_zero(dto.insulin.into_option().map(|r| r.0));
        let percent = drop_cast_zero(dto.percent.into_option().map(|r| r.0));
        let relative = drop_cast_zero(dto.relative.into_option().map(|r| r.0));
        let pre_bolus = drop_cast_zero(dto.pre_bolus.into_option().map(|r| r.0));
        let target_top = drop_cast_zero(dto.target_top.into_option().map(|r| r.0));
        let target_bottom = drop_cast_zero(dto.target_bottom.into_option().map(|r| r.0));
        let glucose_raw = drop_cast_zero(dto.glucose.into_option().map(|r| r.0));
        let duration = dto.duration.into_option().map(|r| r.0);
        let absolute = dto.absolute.into_option().map(|r| r.0);

        let mut glucose_type = sent_text(dto.glucose_type, "glucoseType", doc)?;
        let mut units = sent_text(dto.units, "units", doc)?;
        if glucose_raw.is_none() {
            glucose_type = Sent::Absent;
            units = Sent::Absent;
        }
        let glucose = pin_glucose(glucose_raw, &units, site_units, doc)?;
        let targets = pin_targets(target_top, target_bottom, doc)?;

        let event_type = sent_text(dto.event_type, "eventType", doc)?;
        let is_announcement = announcement_flag(&event_type, dto.is_announcement.map(|v| v.0));

        Ok(Self {
            dedup: Dedup::Standard,
            id,
            identifier,
            created_at: times.created_at,
            utc_offset: Some(times.utc_offset),
            event_type,
            carbs,
            insulin,
            percent,
            relative,
            duration,
            absolute,
            glucose,
            targets,
            pre_bolus,
            notes: sent_text(dto.notes, "notes", doc)?.into_option(),
            fat: dto.fat.map(|v| v.0),
            protein: dto.protein.map(|v| v.0),
            rate: dto.rate.map(|v| v.0),
            entered_by: sent_text(dto.entered_by, "enteredBy", doc)?,
            glucose_type,
            units,
            profile: sent_text(dto.profile, "profile", doc)?,
            sync_identifier: sent_text(dto.sync_identifier, "syncIdentifier", doc)?,
            client_id: sent_text(dto.id, "id", doc)?,
            uuid: sent_text(dto.uuid, "uuid", doc)?,
            nsclient_id: sent_text(dto.nsclient_id, "NSCLIENT_ID", doc)?,
            pump_id: dto.pump_id.map(|v| v.0),
            pump_serial: sent_text(dto.pump_serial, "pumpSerial", doc)?,
            pump_type: sent_text(dto.pump_type, "pumpType", doc)?,
            profile_plugin: sent_text(dto.profile_plugin, "profilePlugin", doc)?,
            date: times.date,
            is_announcement,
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
#[path = "v1_tests.rs"]
mod v1_tests;
