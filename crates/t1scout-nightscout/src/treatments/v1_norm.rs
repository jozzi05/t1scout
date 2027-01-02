//! v1 treatments normalisation: `created_at` / `eventTime`, drop-when-empty fields, glucose and
//! target unit pins, Announcement, and the POST preBolus split (v1-treatments-021…026, 031).

use serde_json::{Map, Value};
use t1scout_core::glucose::{Glucose, GlucoseError, GlucoseTargets, GlucoseUnit};
use t1scout_core::number::FiniteF64;
use t1scout_core::text::BoundedText;
use t1scout_core::time::{DocInstant, UtcOffsetMinutes};

use super::doc::{Dedup, V1TreatmentDoc};
use crate::cast::{CastError, NsUnits, time_clip};
use crate::doc::Sent;
use crate::pipeline::error::{PipelineError, Reason};
use crate::pipeline::extra::{EXTRA_LIMITS, Extra, ExtraBudget};
use crate::pipeline::field::{cast_instant, field_at, field_cast, is_kd35_absent, js_falsy};

/// Drop-when-empty JSON keys (v1-treatments-025). `glucose` also drops `glucoseType` and `units`.
const DROP_WHEN_EMPTY: [&str; 8] = [
    "carbs",
    "insulin",
    "percent",
    "relative",
    "preBolus",
    "targetTop",
    "targetBottom",
    "notes",
];

/// Dates taken from the posted document before the DTO.
pub(crate) struct TreatmentTimes {
    pub created_at: DocInstant,
    pub utc_offset: UtcOffsetMinutes,
    pub date: Sent<DocInstant>,
}

/// `created_at` after the JS-falsy → now rule, then `eventTime` if it is truthy. Offset stays the
/// value from `created_at` (v1-treatments-022/023).
pub(crate) fn treatment_times(
    created_at: Option<&Value>,
    event_time: Option<&Value>,
    date: Option<Value>,
    now: DocInstant,
    doc: Option<usize>,
) -> Result<TreatmentTimes, PipelineError> {
    let (mut at, offset) = created_at_instant(created_at, now, doc)?;
    if let Some(value) = event_time
        && !js_falsy(value)
    {
        at = cast_instant(value, "eventTime", doc)?.0;
    }
    Ok(TreatmentTimes {
        created_at: at,
        utc_offset: offset,
        date: sent_date(date, doc)?,
    })
}

fn created_at_instant(
    value: Option<&Value>,
    now: DocInstant,
    doc: Option<usize>,
) -> Result<(DocInstant, UtcOffsetMinutes), PipelineError> {
    match value {
        None => Ok((now, UtcOffsetMinutes::UTC)),
        Some(value) if js_falsy(value) => Ok((now, UtcOffsetMinutes::UTC)),
        Some(value) => {
            let (at, offset) = cast_instant(value, "created_at", doc)?;
            Ok((at, offset.unwrap_or(UtcOffsetMinutes::UTC)))
        }
    }
}

/// KD-35: `""` and JS-falsy numbers (`0`, `-0`, `0.0`) are stored absent. `false` stays a 400 (KD-3).
fn sent_date(value: Option<Value>, doc: Option<usize>) -> Result<Sent<DocInstant>, PipelineError> {
    match value {
        None => Ok(Sent::Absent),
        Some(Value::Null) => Ok(Sent::Null),
        Some(value) if is_kd35_absent(&value) => Ok(Sent::Absent),
        Some(value) => Ok(Sent::Value(cast_instant(&value, "date", doc)?.0)),
    }
}

/// Drop JSON-falsy drop-when-empty fields. A dropped `glucose` also drops `glucoseType` and `units`.
pub(crate) fn drop_empty_fields(map: &mut Map<String, Value>) {
    for key in DROP_WHEN_EMPTY {
        if map.get(key).is_some_and(js_falsy) {
            map.shift_remove(key);
        }
    }
    let glucose_dropped = match map.get("glucose") {
        None => true,
        Some(value) => js_falsy(value),
    };
    if glucose_dropped {
        map.shift_remove("glucose");
        map.shift_remove("glucoseType");
        map.shift_remove("units");
    }
}

/// `"0"` is truthy as a string, then `Real` → 0, then Nightscout drops it.
pub(crate) fn drop_cast_zero(value: Option<FiniteF64>) -> Option<FiniteF64> {
    value.filter(|n| n.get() != 0.0)
}

/// Pin the glucose unit at write time. Dropped glucose is already `None` with type and units absent.
pub(crate) fn pin_glucose(
    glucose: Option<FiniteF64>,
    units: &Sent<BoundedText<1024>>,
    site_units: Option<GlucoseUnit>,
    doc: Option<usize>,
) -> Result<Option<Glucose>, PipelineError> {
    let Some(value) = glucose else {
        return Ok(None);
    };
    let unit = glucose_unit(units, site_units, doc)?;
    Glucose::new(value, unit)
        .map(Some)
        .map_err(|err| glucose_error(doc, "glucose", err))
}

/// `units` absent, `null` or `""` pins the site unit, or answers 400 on `units` while the site has none (KD-92).
fn glucose_unit(
    units: &Sent<BoundedText<1024>>,
    site_units: Option<GlucoseUnit>,
    doc: Option<usize>,
) -> Result<GlucoseUnit, PipelineError> {
    let site = || {
        site_units.ok_or_else(|| {
            let field = "units".to_owned();
            field_at(doc, "units", Reason::Missing { field })
        })
    };
    match units {
        Sent::Absent | Sent::Null => site(),
        Sent::Value(text) if text.as_str().is_empty() => site(),
        Sent::Value(text) => NsUnits::parse(text.as_str())
            .map(|parsed| parsed.unit)
            .map_err(|_| field_cast(doc, "units", CastError::UnknownUnit)),
    }
}

fn glucose_error(doc: Option<usize>, field: &str, err: GlucoseError) -> PipelineError {
    let cast = match err {
        GlucoseError::UnknownUnit => CastError::UnknownUnit,
        GlucoseError::OutOfRange => CastError::GlucoseOutOfRange,
    };
    field_cast(doc, field, cast)
}

/// v1 targets are mg/dL whatever the site or document `units` (T15). Both dropped → `None`.
pub(crate) fn pin_targets(
    top: Option<FiniteF64>,
    bottom: Option<FiniteF64>,
    doc: Option<usize>,
) -> Result<Option<GlucoseTargets>, PipelineError> {
    if top.is_none() && bottom.is_none() {
        return Ok(None);
    }
    if let Some(value) = top {
        Glucose::new(value, GlucoseUnit::MgDl)
            .map_err(|err| glucose_error(doc, "targetTop", err))?;
    }
    if let Some(value) = bottom {
        Glucose::new(value, GlucoseUnit::MgDl)
            .map_err(|err| glucose_error(doc, "targetBottom", err))?;
    }
    // Cannot fail after the per-field checks above; the mapping is only a guard.
    GlucoseTargets::new(GlucoseUnit::MgDl, top, bottom)
        .map(Some)
        .map_err(|err| glucose_error(doc, "targetTop", err))
}

/// Exact `eventType == "Announcement"` sets `isAnnouncement` true (v1-treatments-026).
pub(crate) fn announcement_flag(
    event_type: &Sent<BoundedText<1024>>,
    posted: Sent<bool>,
) -> Sent<bool> {
    match event_type {
        Sent::Value(text) if text.as_str() == "Announcement" => Sent::Value(true),
        _ => posted,
    }
}

/// POST only. `pre_bolus` `Some` and `carbs` `Some` → parent without carbs, then companion.
/// KD-31: `pre_bolus` set and `carbs` `None` → no companion. PUT never calls this.
pub(crate) fn split_pre_bolus(
    doc: V1TreatmentDoc,
    index: Option<usize>,
) -> Result<Vec<V1TreatmentDoc>, PipelineError> {
    let (Some(minutes), Some(carbs)) = (doc.pre_bolus, doc.carbs) else {
        return Ok(vec![doc]);
    };
    let companion = companion_of(&doc, minutes, carbs, index)?;
    let parent = V1TreatmentDoc { carbs: None, ..doc };
    Ok(vec![parent, companion])
}

fn companion_of(
    parent: &V1TreatmentDoc,
    minutes: FiniteF64,
    carbs: FiniteF64,
    doc: Option<usize>,
) -> Result<V1TreatmentDoc, PipelineError> {
    let created_at = companion_instant(parent.created_at, minutes, doc)?;
    Ok(V1TreatmentDoc {
        dedup: Dedup::PreBolusCompanion,
        id: None,
        identifier: Sent::Absent,
        created_at,
        utc_offset: None,
        event_type: parent.event_type.clone(),
        carbs: Some(carbs),
        insulin: None,
        percent: None,
        relative: None,
        duration: None,
        absolute: None,
        glucose: None,
        targets: None,
        pre_bolus: None,
        notes: parent.notes.clone(),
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
        extra: empty_extra()?,
    })
}

fn companion_instant(
    parent: DocInstant,
    minutes: FiniteF64,
    doc: Option<usize>,
) -> Result<DocInstant, PipelineError> {
    // DocInstant is inside ±2^53, so the i64 → f64 cast is exact.
    #[expect(
        clippy::cast_precision_loss,
        reason = "DocInstant range is inside ±2^53"
    )]
    let parent_ms = parent.get().get() as f64;
    let sum = parent_ms + minutes.get() * 60_000.0;
    let Some(ms) = time_clip(sum) else {
        return Err(field_cast(doc, "preBolus", CastError::OutOfRange));
    };
    DocInstant::new(ms).map_err(|_| field_cast(doc, "preBolus", CastError::OutOfRange))
}

fn empty_extra() -> Result<Extra, PipelineError> {
    Extra::check(Map::new(), "", &mut ExtraBudget::new(&EXTRA_LIMITS))
        .map_err(|err| PipelineError::Extra { doc: None, err })
}
