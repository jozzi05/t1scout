//! Nightscout profile document translation (#129): posted v1 objects and import documents into
//! already-pinned [`super::NsProfileWrite`]. No SQL. The later route sanitises, then calls
//! [`translate_posted_batch`]; this module assumes that step is done (ADR 0006 §3 step 2).
//!
//! Store- and item-level unknown keys, store `units` text, non-canonical schedule `time` text and posted
//! string spellings of modelled numbers go to the store and schedule companions. Profile-level unknown keys
//! go to document `extra`. [`super::document::to_document`] rebuilds the Nightscout object from a stored
//! profile. The v1 profile POST/PUT route and the import runner do not ship in this slice; import also
//! needs a write path that keeps source `srvCreated` / `srvModified`.

use std::collections::HashSet;
use std::fmt;

use axum::http::StatusCode;
use indexmap::IndexMap;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use t1scout_core::glucose::{Glucose, GlucoseUnit};
use t1scout_core::number::FiniteF64;
use t1scout_core::profile::{
    GlucosePoint, MAX_SCHEDULE_ITEMS, MAX_STORES_PER_PROFILE, SchedulePoint, SecondOfDay, Validity,
};
use t1scout_core::text::BoundedText;
use t1scout_core::time::DocInstant;

use super::document::canonical_hhmm;
use super::{NsItemWrite, NsProfileWrite, NsStorePart, NsStoreWrite};
use crate::cast::{Bool, CastError, Instant, Integer, NsUnits, Real, Text};
use crate::doc::NsId;
use crate::ids::{ns_id_lookup_key, parse_object_id};
use crate::pipeline::MAX_V1_WRITE_DOCUMENTS;
use crate::pipeline::caps::{self};
use crate::pipeline::error::{
    FieldPath, PipelineError, Reason, V1ErrorBody, cap_text, deserialize_document,
};
use crate::pipeline::extra::{EXTRA_LIMITS, Extra, ExtraBudget};

/// Clock and units used while translating. Posted: t1scout site display units. Import: source site units.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ProfileTranslateCtx {
    pub now: DocInstant,
    pub site_units: GlucoseUnit,
}

/// Posted-path error. `InvalidId` has its own v1 body (v1-profile-021).
#[derive(Debug, thiserror::Error)]
pub(crate) enum ProfileTranslateError {
    #[error(transparent)]
    Pipeline(#[from] PipelineError),
    #[error("Invalid _id format")]
    InvalidId { doc: Option<usize> },
}

impl ProfileTranslateError {
    /// v1 JSON body for the later route. Messages never echo `_id` text (KD-57).
    pub(crate) fn v1_body(&self) -> (StatusCode, V1ErrorBody) {
        match self {
            Self::Pipeline(err) => err.v1_body(),
            Self::InvalidId { .. } => (
                StatusCode::BAD_REQUEST,
                V1ErrorBody::Status {
                    status: StatusCode::BAD_REQUEST.as_u16(),
                    message: std::borrow::Cow::Borrowed("Invalid _id format"),
                    description: "Must be 24-character hex string or omit for auto-generation."
                        .to_owned(),
                },
            ),
        }
    }
}

/// One accepted import document. Source stamps stay off `extra` for the runner.
#[derive(Debug)]
pub(crate) struct ImportAccepted {
    pub write: NsProfileWrite,
    pub srv_created: Option<Value>,
    pub srv_modified: Option<Value>,
}

/// Why an import document was skipped. Display names the field or reason, never a health value.
#[derive(Debug)]
pub(crate) struct ImportSkip {
    pub id: Option<String>,
    pub index: usize,
    pub reason: ImportSkipReason,
}

#[derive(Debug)]
pub(crate) enum ImportSkipReason {
    /// mig-id-004: `_id` absent.
    MissingId,
    /// mig-id-003: `null`, number, bool, array, object other than `{$oid: 24-hex}`, empty or over-long string.
    UnsupportedId,
    /// mig-id-002: lookup key already in `seen`.
    DuplicateId,
    Pipeline(PipelineError),
}

impl fmt::Display for ImportSkipReason {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::MissingId => f.write_str("missing _id"),
            Self::UnsupportedId => f.write_str("unsupported _id"),
            Self::DuplicateId => f.write_str("duplicate _id"),
            Self::Pipeline(err) => err.fmt(f),
        }
    }
}

impl fmt::Display for ImportSkip {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "document [{}]: {}", self.index, self.reason)?;
        if let Some(id) = &self.id {
            write!(f, " (_id {id})")?;
        }
        Ok(())
    }
}

/// Writes and skips of one import batch. Continues after a skip (mig-doc-010).
#[derive(Debug)]
pub(crate) struct ImportBatch {
    pub writes: Vec<ImportAccepted>,
    pub skipped: Vec<ImportSkip>,
}

#[derive(Debug, Deserialize)]
struct V1ProfileDto {
    #[serde(default)]
    created_at: Option<Value>,
    #[serde(default, rename = "startDate")]
    start_date: Option<Value>,
    #[serde(default)]
    units: Option<Value>,
    #[serde(default, rename = "_id")]
    ns_id: Option<Value>,
    #[serde(default)]
    store: Option<IndexMap<String, StoreDto>>,
    #[serde(default, rename = "isValid")]
    is_valid: Option<Bool>,
    #[serde(default, rename = "defaultProfile")]
    default_profile: Option<Text<256>>,
    #[serde(default)]
    identifier: Option<Text<1024>>,
    #[serde(default)]
    subject: Option<Text<256>>,
    #[serde(default, rename = "modifiedBy")]
    modified_by: Option<Text<256>>,
    #[serde(default)]
    app: Option<Text<1024>>,
    #[serde(default, rename = "isReadOnly")]
    is_read_only: Option<Bool>,
    #[serde(default, rename = "readOnly")]
    read_only: Option<Bool>,
    #[serde(default)]
    readonly: Option<Bool>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Debug, Deserialize)]
struct StoreDto {
    #[serde(default)]
    units: Option<Value>,
    #[serde(default)]
    dia: Option<Value>,
    #[serde(default)]
    carbs_hr: Option<Value>,
    #[serde(default)]
    delay: Option<Value>,
    #[serde(default)]
    timezone: Option<Text<1024>>,
    #[serde(default)]
    basal: Vec<ItemDto>,
    #[serde(default)]
    carbratio: Vec<ItemDto>,
    #[serde(default)]
    sens: Vec<ItemDto>,
    #[serde(default)]
    target_low: Vec<ItemDto>,
    #[serde(default)]
    target_high: Vec<ItemDto>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Debug, Deserialize)]
struct ItemDto {
    value: Value,
    #[serde(default)]
    time: Option<Value>,
    #[serde(default, rename = "timeAsSeconds")]
    time_as_seconds: Option<Value>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

enum UnitsPin {
    Absent,
    Empty,
    Known { unit: GlucoseUnit, text: String },
    Unknown,
}

/// One posted document. `doc_index` is `Some(i)` in a v1 array body.
pub(crate) fn translate_posted(
    doc: Value,
    ctx: &ProfileTranslateCtx,
    doc_index: Option<usize>,
) -> Result<NsProfileWrite, ProfileTranslateError> {
    let converted = convert_document(doc, ctx, doc_index, IdMode::Posted)?;
    Ok(converted.write)
}

/// Posted object or array of objects. Empty array → `[]`. First error fails the batch (KD-51).
pub(crate) fn translate_posted_batch(
    value: Value,
    ctx: &ProfileTranslateCtx,
) -> Result<Vec<NsProfileWrite>, ProfileTranslateError> {
    match value {
        Value::Object(_) => translate_posted(value, ctx, None).map(|write| vec![write]),
        Value::Array(docs) => {
            if docs.len() > MAX_V1_WRITE_DOCUMENTS {
                return Err(PipelineError::TooManyDocuments { what: "profiles" }.into());
            }
            docs.into_iter()
                .enumerate()
                .map(|(i, doc)| translate_posted(doc, ctx, Some(i)))
                .collect()
        }
        _ => Err(PipelineError::InvalidPayload { what: "profile" }.into()),
    }
}

/// One import document. Failures become skips. Only an accepted document inserts into `seen`.
pub(crate) fn translate_import(
    doc: Value,
    ctx: &ProfileTranslateCtx,
    index: usize,
    seen: &mut HashSet<String>,
) -> Result<ImportAccepted, ImportSkip> {
    let skip_id = skip_id_text(&doc);
    let skip = |reason: ImportSkipReason| ImportSkip {
        id: skip_id.clone(),
        index,
        reason,
    };
    if !doc.is_object() {
        return Err(skip(ImportSkipReason::Pipeline(field_invalid(
            Some(index),
            "",
        ))));
    }
    match import_ns_id(raw_id(&doc)) {
        Err(reason) => Err(skip(reason)),
        Ok(ns_id) => {
            let key = ns_id_lookup_key(ns_id.as_str()).into_owned();
            if seen.contains(&key) {
                return Err(skip(ImportSkipReason::DuplicateId));
            }
            match convert_document(doc, ctx, Some(index), IdMode::Import(ns_id)) {
                Ok(converted) => {
                    seen.insert(key);
                    Ok(ImportAccepted {
                        write: converted.write,
                        srv_created: converted.srv_created,
                        srv_modified: converted.srv_modified,
                    })
                }
                Err(ProfileTranslateError::Pipeline(err)) => {
                    Err(skip(ImportSkipReason::Pipeline(err)))
                }
                Err(ProfileTranslateError::InvalidId { .. }) => {
                    Err(skip(ImportSkipReason::UnsupportedId))
                }
            }
        }
    }
}

/// Import batch. `seen` holds lookup keys for the whole import.
pub(crate) fn translate_import_batch(
    docs: Vec<Value>,
    ctx: &ProfileTranslateCtx,
    seen: &mut HashSet<String>,
) -> ImportBatch {
    let mut writes = Vec::new();
    let mut skipped = Vec::new();
    for (index, doc) in docs.into_iter().enumerate() {
        match translate_import(doc, ctx, index, seen) {
            Ok(accepted) => writes.push(accepted),
            Err(skip) => skipped.push(skip),
        }
    }
    ImportBatch { writes, skipped }
}

enum IdMode {
    Posted,
    Import(NsId),
}

struct Converted {
    write: NsProfileWrite,
    srv_created: Option<Value>,
    srv_modified: Option<Value>,
}

fn convert_document(
    doc: Value,
    ctx: &ProfileTranslateCtx,
    doc_index: Option<usize>,
    id_mode: IdMode,
) -> Result<Converted, ProfileTranslateError> {
    if !doc.is_object() {
        return Err(field_invalid(doc_index, "").into());
    }
    caps::check_document(&doc).map_err(|cap| PipelineError::Cap {
        doc: doc_index,
        cap,
    })?;
    let posted_id = match &id_mode {
        IdMode::Posted => Some(posted_ns_id(raw_id(&doc), doc_index)?),
        IdMode::Import(_) => None,
    };
    let ns_id = match id_mode {
        IdMode::Posted => posted_id.flatten(),
        IdMode::Import(id) => Some(id),
    };
    let mut dto: V1ProfileDto = deserialize_document(doc, doc_index)?;
    let _ = dto.ns_id.take();
    let srv_created = dto.extra.shift_remove("srvCreated");
    let srv_modified = dto.extra.shift_remove("srvModified");
    dto.extra.shift_remove("_id");

    let recorded_at = recorded_at(dto.created_at.as_ref(), ctx, doc_index)?;
    let valid_from = valid_from(dto.start_date.as_ref(), doc_index)?;
    let validity = validity(dto.is_valid);
    let (units, units_text) = pin_profile_units(dto.units.as_ref(), ctx, doc_index)?;
    let default_store = dto
        .default_profile
        .map(|text| bounded(text.0, 256, doc_index, "defaultProfile"))
        .transpose()?;
    let mut budget = ExtraBudget::new(&EXTRA_LIMITS);
    let extra = Extra::check(dto.extra, "", &mut budget).map_err(|err| PipelineError::Extra {
        doc: doc_index,
        err,
    })?;
    let stores = convert_stores(dto.store, units, doc_index, &mut budget)?;

    Ok(Converted {
        write: NsProfileWrite {
            recorded_at,
            valid_from,
            default_store,
            units,
            stores,
            validity,
            ns_id,
            identifier: optional_text(dto.identifier, 1024, doc_index, "identifier")?,
            subject: optional_text(dto.subject, 256, doc_index, "subject")?,
            modified_by: optional_text(dto.modified_by, 256, doc_index, "modifiedBy")?,
            app: optional_text(dto.app, 1024, doc_index, "app")?,
            is_read_only: dto.is_read_only.map(|flag| flag.0),
            read_only: dto.read_only.map(|flag| flag.0),
            readonly: dto.readonly.map(|flag| flag.0),
            units_text,
            extra,
        },
        srv_created,
        srv_modified,
    })
}

fn raw_id(doc: &Value) -> Option<&Value> {
    doc.as_object().and_then(|map| map.get("_id"))
}

fn skip_id_text(doc: &Value) -> Option<String> {
    match raw_id(doc) {
        Some(Value::String(text)) => Some(cap_text(text)),
        Some(Value::Object(map)) => map.get("$oid").and_then(Value::as_str).map(cap_text),
        _ => None,
    }
}

fn posted_ns_id(
    id: Option<&Value>,
    doc_index: Option<usize>,
) -> Result<Option<NsId>, ProfileTranslateError> {
    match id {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => parse_object_id(text)
            .map(NsId::object)
            .map(Some)
            .ok_or(ProfileTranslateError::InvalidId { doc: doc_index }),
        Some(_) => Err(ProfileTranslateError::InvalidId { doc: doc_index }),
    }
}

fn import_ns_id(id: Option<&Value>) -> Result<NsId, ImportSkipReason> {
    match id {
        None => Err(ImportSkipReason::MissingId),
        Some(Value::Null) => Err(ImportSkipReason::UnsupportedId),
        Some(Value::String(text)) => {
            NsId::text(text.clone()).map_err(|_| ImportSkipReason::UnsupportedId)
        }
        Some(Value::Object(map)) if map.len() == 1 => match map.get("$oid") {
            Some(Value::String(hex)) => parse_object_id(hex)
                .map(NsId::object)
                .ok_or(ImportSkipReason::UnsupportedId),
            _ => Err(ImportSkipReason::UnsupportedId),
        },
        Some(_) => Err(ImportSkipReason::UnsupportedId),
    }
}

fn recorded_at(
    value: Option<&Value>,
    ctx: &ProfileTranslateCtx,
    doc_index: Option<usize>,
) -> Result<DocInstant, ProfileTranslateError> {
    if value.is_none_or(js_falsy) {
        return Ok(ctx.now);
    }
    instant_field(value, doc_index, "created_at")
}

fn valid_from(
    value: Option<&Value>,
    doc_index: Option<usize>,
) -> Result<Option<DocInstant>, ProfileTranslateError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(_) => instant_field(value, doc_index, "startDate").map(Some),
    }
}

fn instant_field(
    value: Option<&Value>,
    doc_index: Option<usize>,
    path: &str,
) -> Result<DocInstant, ProfileTranslateError> {
    let Some(value) = value else {
        return Err(field_cast(doc_index, path, CastError::NotADate).into());
    };
    let instant =
        cast_value::<Instant>(value).map_err(|reason| field_at(doc_index, path, reason))?;
    DocInstant::new(instant.0.at.get())
        .map_err(|_| field_cast(doc_index, path, CastError::NotADate).into())
}

fn validity(flag: Option<Bool>) -> Validity {
    match flag {
        None | Some(Bool(true)) => Validity::Valid,
        Some(Bool(false)) => Validity::Deleted,
    }
}

fn pin_units(value: Option<&Value>) -> UnitsPin {
    match value {
        None | Some(Value::Null) => UnitsPin::Absent,
        Some(Value::String(text)) if text.is_empty() => UnitsPin::Empty,
        Some(Value::String(text)) => match NsUnits::deserialize(&Value::String(text.clone())) {
            Ok(units) => UnitsPin::Known {
                unit: units.unit,
                text: text.clone(),
            },
            Err(_) => UnitsPin::Unknown,
        },
        Some(_) => UnitsPin::Unknown,
    }
}

fn pin_profile_units(
    value: Option<&Value>,
    ctx: &ProfileTranslateCtx,
    doc_index: Option<usize>,
) -> Result<(GlucoseUnit, Option<BoundedText<1024>>), ProfileTranslateError> {
    match pin_units(value) {
        UnitsPin::Absent => Ok((ctx.site_units, None)),
        UnitsPin::Empty => Ok((
            ctx.site_units,
            Some(bounded(String::new(), 1024, doc_index, "units")?),
        )),
        UnitsPin::Known { unit, text } => {
            Ok((unit, Some(bounded(text, 1024, doc_index, "units")?)))
        }
        UnitsPin::Unknown => Err(field_cast(doc_index, "units", CastError::UnknownUnit).into()),
    }
}

fn convert_stores(
    store: Option<IndexMap<String, StoreDto>>,
    profile_units: GlucoseUnit,
    doc_index: Option<usize>,
    budget: &mut ExtraBudget,
) -> Result<Vec<NsStorePart>, ProfileTranslateError> {
    let Some(store) = store else {
        return Ok(Vec::new());
    };
    if store.len() > MAX_STORES_PER_PROFILE {
        return Err(field_cast(doc_index, "store", CastError::TooManyStores).into());
    }
    let mut stores = Vec::with_capacity(store.len());
    for (name, dto) in store {
        stores.push(convert_store(name, dto, profile_units, doc_index, budget)?);
    }
    Ok(stores)
}

fn convert_store(
    name: String,
    dto: StoreDto,
    profile_units: GlucoseUnit,
    doc_index: Option<usize>,
    budget: &mut ExtraBudget,
) -> Result<NsStorePart, ProfileTranslateError> {
    let name_text = BoundedText::<256>::new(name.clone())
        .map_err(|_| field_cast(doc_index, "store", CastError::TooLong { max: 256 }))?;
    let units_path = format!("store.{name}.units");
    let (units, units_text) = match pin_units(dto.units.as_ref()) {
        UnitsPin::Known { unit, text } => {
            (unit, Some(bounded(text, 1024, doc_index, &units_path)?))
        }
        UnitsPin::Empty => (
            profile_units,
            Some(bounded(String::new(), 1024, doc_index, &units_path)?),
        ),
        UnitsPin::Absent => (profile_units, None),
        UnitsPin::Unknown => {
            return Err(field_cast(doc_index, &units_path, CastError::UnknownUnit).into());
        }
    };
    let timezone = dto
        .timezone
        .map(|text| bounded(text.0, 1024, doc_index, &format!("store.{name}.timezone")))
        .transpose()?;
    let (dia, dia_text) = optional_real(dto.dia.as_ref(), doc_index, &format!("store.{name}.dia"))?;
    let (carbs_hr, carbs_hr_text) = optional_real(
        dto.carbs_hr.as_ref(),
        doc_index,
        &format!("store.{name}.carbs_hr"),
    )?;
    let (delay, delay_text) = optional_real(
        dto.delay.as_ref(),
        doc_index,
        &format!("store.{name}.delay"),
    )?;
    let extra = Extra::check(dto.extra, &format!("store.{name}"), budget).map_err(|err| {
        PipelineError::Extra {
            doc: doc_index,
            err,
        }
    })?;
    Ok(NsStorePart {
        name: name_text,
        units,
        dia,
        carbs_hr,
        delay,
        timezone,
        ns: NsStoreWrite {
            units_text,
            dia_text,
            carbs_hr_text,
            delay_text,
            extra,
        },
        basal: convert_plain(dto.basal, &name, "basal", doc_index, budget)?,
        carbratio: convert_plain(dto.carbratio, &name, "carbratio", doc_index, budget)?,
        sens: convert_glucose(dto.sens, &name, "sens", units, doc_index, budget)?,
        target_low: convert_glucose(
            dto.target_low,
            &name,
            "target_low",
            units,
            doc_index,
            budget,
        )?,
        target_high: convert_glucose(
            dto.target_high,
            &name,
            "target_high",
            units,
            doc_index,
            budget,
        )?,
    })
}

fn convert_plain(
    items: Vec<ItemDto>,
    store: &str,
    kind: &str,
    doc_index: Option<usize>,
    budget: &mut ExtraBudget,
) -> Result<Vec<(SchedulePoint, NsItemWrite)>, ProfileTranslateError> {
    cap_schedule(items.len(), store, kind, doc_index)?;
    items
        .into_iter()
        .enumerate()
        .map(|(i, item)| {
            let path = format!("store.{store}.{kind}[{i}].value");
            let (value, value_text) = spelled_real(&item.value, doc_index, &path)?;
            let seconds = item_seconds(&item, store, kind, i, doc_index)?;
            let ns = item_write(
                item,
                value_text,
                &format!("store.{store}.{kind}[{i}]"),
                seconds,
                doc_index,
                budget,
            )?;
            Ok((
                SchedulePoint {
                    seconds,
                    value: value.0,
                },
                ns,
            ))
        })
        .collect()
}

fn convert_glucose(
    items: Vec<ItemDto>,
    store: &str,
    kind: &str,
    units: GlucoseUnit,
    doc_index: Option<usize>,
    budget: &mut ExtraBudget,
) -> Result<Vec<(GlucosePoint, NsItemWrite)>, ProfileTranslateError> {
    cap_schedule(items.len(), store, kind, doc_index)?;
    items
        .into_iter()
        .enumerate()
        .map(|(i, item)| {
            let path = format!("store.{store}.{kind}[{i}].value");
            let (real, value_text) = spelled_real(&item.value, doc_index, &path)?;
            let value = Glucose::new(real.0, units)
                .map_err(|_| field_cast(doc_index, &path, CastError::GlucoseOutOfRange))?;
            let seconds = item_seconds(&item, store, kind, i, doc_index)?;
            let ns = item_write(
                item,
                value_text,
                &format!("store.{store}.{kind}[{i}]"),
                seconds,
                doc_index,
                budget,
            )?;
            Ok((GlucosePoint { seconds, value }, ns))
        })
        .collect()
}

fn cap_schedule(
    len: usize,
    store: &str,
    kind: &str,
    doc_index: Option<usize>,
) -> Result<(), ProfileTranslateError> {
    if len > MAX_SCHEDULE_ITEMS {
        Err(field_cast(
            doc_index,
            &format!("store.{store}.{kind}"),
            CastError::TooManyScheduleItems,
        )
        .into())
    } else {
        Ok(())
    }
}

fn item_seconds(
    item: &ItemDto,
    store: &str,
    kind: &str,
    index: usize,
    doc_index: Option<usize>,
) -> Result<SecondOfDay, ProfileTranslateError> {
    let time_path = format!("store.{store}.{kind}[{index}].time");
    let tas_path = format!("store.{store}.{kind}[{index}].timeAsSeconds");
    match item.time.as_ref() {
        None => fallback_seconds(item.time_as_seconds.as_ref(), doc_index, &tas_path),
        Some(time) if js_falsy(time) => {
            fallback_seconds(item.time_as_seconds.as_ref(), doc_index, &tas_path)
        }
        Some(Value::String(text)) => {
            check_text_len(text, 1024, doc_index, &time_path)?;
            match parse_hhmm(text) {
                Some(seconds) => SecondOfDay::new(seconds)
                    .map_err(|_| field_cast(doc_index, &time_path, CastError::BadTime).into()),
                None => Err(field_cast(doc_index, &time_path, CastError::BadTime).into()),
            }
        }
        Some(_) => Err(field_cast(doc_index, &time_path, CastError::BadTime).into()),
    }
}

fn fallback_seconds(
    value: Option<&Value>,
    doc_index: Option<usize>,
    path: &str,
) -> Result<SecondOfDay, ProfileTranslateError> {
    let Some(value) = value else {
        return Err(field_missing(doc_index, path, "timeAsSeconds").into());
    };
    if let Value::String(text) = value {
        check_text_len(text, 1024, doc_index, path)?;
    }
    let integer =
        cast_value::<Integer>(value).map_err(|reason| field_at(doc_index, path, reason))?;
    SecondOfDay::try_from(integer.0)
        .map_err(|_| field_cast(doc_index, path, CastError::OutOfRange).into())
}

fn item_write(
    item: ItemDto,
    value_text: Option<BoundedText<1024>>,
    level: &str,
    seconds: SecondOfDay,
    doc_index: Option<usize>,
    budget: &mut ExtraBudget,
) -> Result<NsItemWrite, ProfileTranslateError> {
    let extra = Extra::check(item.extra, level, budget).map_err(|err| PipelineError::Extra {
        doc: doc_index,
        err,
    })?;
    Ok(NsItemWrite {
        time_text: kept_time_text(item.time.as_ref(), seconds, doc_index, level)?,
        value_text,
        time_as_seconds_text: kept_time_as_seconds_text(
            item.time_as_seconds.as_ref(),
            seconds,
            doc_index,
            &format!("{level}.timeAsSeconds"),
        )?,
        extra,
    })
}

fn kept_time_text(
    time: Option<&Value>,
    seconds: SecondOfDay,
    doc_index: Option<usize>,
    level: &str,
) -> Result<Option<BoundedText<1024>>, ProfileTranslateError> {
    let Some(Value::String(text)) = time else {
        return Ok(None);
    };
    if text.is_empty() {
        return Ok(None);
    }
    let path = format!("{level}.time");
    let bounded = bounded(text.clone(), 1024, doc_index, &path)?;
    if text == &canonical_hhmm(seconds.get()) {
        Ok(None)
    } else {
        Ok(Some(bounded))
    }
}

/// Keep a string `timeAsSeconds` only when it casts to the stored seconds. A conflicting or junk
/// spelling is dropped; output then derives `timeAsSeconds` from those seconds.
fn kept_time_as_seconds_text(
    value: Option<&Value>,
    seconds: SecondOfDay,
    doc_index: Option<usize>,
    path: &str,
) -> Result<Option<BoundedText<1024>>, ProfileTranslateError> {
    let Some(value) = value else {
        return Ok(None);
    };
    let Value::String(text) = value else {
        return Ok(None);
    };
    let Ok(integer) = cast_value::<Integer>(value) else {
        return Ok(None);
    };
    if integer.0 != i64::from(seconds.get()) {
        return Ok(None);
    }
    Ok(Some(bounded(text.clone(), 1024, doc_index, path)?))
}

fn optional_real(
    value: Option<&Value>,
    doc_index: Option<usize>,
    path: &str,
) -> Result<(Option<FiniteF64>, Option<BoundedText<1024>>), ProfileTranslateError> {
    match value {
        None | Some(Value::Null) => Ok((None, None)),
        Some(value) => {
            let (real, spelling) = spelled_real(value, doc_index, path)?;
            Ok((Some(real.0), spelling))
        }
    }
}

/// Cap a string spelling first, then cast. The kept [`BoundedText`] is the posted spelling.
fn spelled_real(
    value: &Value,
    doc_index: Option<usize>,
    path: &str,
) -> Result<(Real, Option<BoundedText<1024>>), ProfileTranslateError> {
    let spelling = match value {
        Value::String(text) => Some(bounded(text.clone(), 1024, doc_index, path)?),
        _ => None,
    };
    let real = cast_value::<Real>(value).map_err(|reason| field_at(doc_index, path, reason))?;
    Ok((real, spelling))
}

/// `H{1,2}:MM[:SS]`; minutes and seconds `00..=59`; hours such that the total is `0..=86399`. Seconds in
/// `:SS` are ignored after the form check. `None` when the form does not match or the total is out of range.
fn parse_hhmm(text: &str) -> Option<u32> {
    let (hours, rest) = text.split_once(':')?;
    if hours.is_empty() || hours.len() > 2 || !hours.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (minutes, seconds) = match rest.split_once(':') {
        None => (rest, None),
        Some((minutes, seconds)) => (minutes, Some(seconds)),
    };
    if minutes.len() != 2 || !minutes.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if let Some(seconds) = seconds
        && (seconds.len() != 2 || !seconds.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let hours: u32 = hours.parse().ok()?;
    let minutes: u32 = minutes.parse().ok()?;
    if minutes > 59 {
        return None;
    }
    if let Some(seconds) = seconds {
        let seconds: u32 = seconds.parse().ok()?;
        if seconds > 59 {
            return None;
        }
    }
    let total = hours
        .checked_mul(3600)?
        .checked_add(minutes.checked_mul(60)?)?;
    (total <= SecondOfDay::MAX).then_some(total)
}

fn js_falsy(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => true,
        Value::String(text) => text.is_empty(),
        Value::Number(number) => number.as_f64() == Some(0.0),
        _ => false,
    }
}

fn optional_text<const MAX: usize>(
    text: Option<Text<MAX>>,
    max: usize,
    doc_index: Option<usize>,
    path: &str,
) -> Result<Option<BoundedText<MAX>>, ProfileTranslateError> {
    text.map(|text| bounded(text.0, max, doc_index, path))
        .transpose()
}

fn check_text_len(
    text: &str,
    max: usize,
    doc_index: Option<usize>,
    path: &str,
) -> Result<(), ProfileTranslateError> {
    if text.len() > max && text.chars().count() > max {
        Err(field_cast(doc_index, path, CastError::TooLong { max }).into())
    } else {
        Ok(())
    }
}

fn bounded<const MAX: usize>(
    text: String,
    max: usize,
    doc_index: Option<usize>,
    path: &str,
) -> Result<BoundedText<MAX>, ProfileTranslateError> {
    BoundedText::new(text)
        .map_err(|_| field_cast(doc_index, path, CastError::TooLong { max }).into())
}

fn cast_value<T: DeserializeOwned>(value: &Value) -> Result<T, Reason> {
    T::deserialize(value).map_err(|err| {
        CastError::from_message(&err.to_string())
            .map(Reason::Cast)
            .unwrap_or(Reason::Invalid)
    })
}

fn field_cast(doc: Option<usize>, path: &str, err: CastError) -> PipelineError {
    field_at(doc, path, Reason::Cast(err))
}

fn field_missing(doc: Option<usize>, path: &str, field: &str) -> PipelineError {
    field_at(
        doc,
        path,
        Reason::Missing {
            field: field.to_owned(),
        },
    )
}

fn field_invalid(doc: Option<usize>, path: &str) -> PipelineError {
    field_at(doc, path, Reason::Invalid)
}

/// Same `[i].` prefix and [`cap_text`] rule as [`deserialize_document`] for a non-empty path.
fn field_at(doc: Option<usize>, path: &str, reason: Reason) -> PipelineError {
    let rendered = if path.is_empty() {
        match doc {
            None => FieldPath::Document,
            Some(i) => FieldPath::At(format!("[{i}]")),
        }
    } else {
        match doc {
            None => FieldPath::At(cap_text(path)),
            Some(i) => FieldPath::At(cap_text(&format!("[{i}].{path}"))),
        }
    };
    PipelineError::Field {
        path: rendered,
        reason,
    }
}
