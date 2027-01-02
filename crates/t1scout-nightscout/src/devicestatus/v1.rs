//! v1 device-status request body → [`V1DevicestatusDoc`] (pipeline steps 1–7). No HTTP route yet.
//!
//! Typed device leaves follow KD-39: a failed cast leaves the column NULL and keeps the sent value in
//! `original`. `_id`, `created_at`, parent `device`, `isValid` and Nightscout identity fields still reject (KD-44).
//!
//! As Nightscout (`lib/server/devicestatus.js`), `utcOffset` is always the zone of `created_at`, 0 without one; a
//! sent `utcOffset` is dropped (never a 400). Markup is sanitised before anything is read or kept, so `original`
//! and the typed text columns hold the sanitised text. Client-sent `srvModified` / `srvCreated` never reach
//! `original`. `isValid: false` stores the document soft-deleted.

use axum::body::Bytes;
use bson::oid::ObjectId;
use serde_json::{Map, Value};
use t1scout_core::devicestatus::{
    DeviceStatusValues, LoopValues, OpenapsValues, PumpValues, UploaderValues, Validity,
};
use t1scout_core::number::FiniteF64;
use t1scout_core::text::BoundedText;
use t1scout_core::time::{DocInstant, EpochMillis, UtcOffsetMinutes};

use super::doc::V1DevicestatusDoc;
use super::original::{Original, OriginalError};
use crate::cast::{Bool, CastError, Instant, Integer, Real, Text};
use crate::ids::parse_object_id;
use crate::pipeline::MAX_V1_WRITE_DOCUMENTS;
use crate::pipeline::caps::check_document;
use crate::pipeline::error::{PipelineError, Reason};
use crate::pipeline::field::{cast_instant, cast_value, field_at, field_cast, js_falsy};
use crate::pipeline::parse::parse_body;
use crate::pipeline::sanitise::{MarkupBudget, purify_document};

/// Nightscout `PREDICTIONS_MAX_SIZE` (v1-devicestatus-023).
const PREDBGS_MAX: usize = 288;
const PREDBGS_KEYS: [&str; 4] = ["IOB", "COB", "UAM", "ZT"];

/// Failure of the v1 device-status prepare functions. Pipeline and original-cap errors become a later 400.
#[derive(Debug, thiserror::Error)]
pub(crate) enum PrepareV1DevicestatusError {
    /// Later 400 via [`PipelineError::v1_body`].
    #[error(transparent)]
    Pipeline(#[from] PipelineError),
    /// Later 400. `original` over 512 KiB or 256 keys (KD-45).
    #[error("{}{err}", original_prefix(*.doc))]
    Original {
        doc: Option<usize>,
        err: OriginalError,
    },
    /// Later 400 `Invalid _id format` (v1-devicestatus-021): a sent `_id` that is not a 24-hex string.
    #[error("Invalid _id format")]
    InvalidId { doc: Option<usize> },
    /// The blocking task panicked or was cancelled.
    #[error("preparing v1 device status failed")]
    Join(#[source] tokio::task::JoinError),
    /// `Clock::now()` is outside [`DocInstant`].
    #[error("clock instant is outside the supported range")]
    Clock,
}

fn original_prefix(doc: Option<usize>) -> String {
    doc.map_or_else(String::new, |i| format!("document [{i}]: "))
}

/// Sync POST body of steps 1–7. `now` is already a `DocInstant`. 16 MiB stays on the later route.
pub(crate) fn prepare_v1_devicestatus_post_sync(
    bytes: &[u8],
    now: DocInstant,
) -> Result<Vec<V1DevicestatusDoc>, PrepareV1DevicestatusError> {
    let (docs, array) = post_documents(parsed_object_or_array(parse_body(bytes)?)?)?;
    convert_batch(docs, now, array)
}

/// ONE `spawn_blocking`. Converts `now` to `DocInstant` **before** spawn. No site setting is read: device status
/// stores no glucose value in a typed column.
#[cfg_attr(
    test,
    expect(dead_code, reason = "first used by the v1 devicestatus routes")
)]
pub(crate) async fn prepare_v1_devicestatus_post(
    bytes: Bytes,
    now: EpochMillis,
) -> Result<Vec<V1DevicestatusDoc>, PrepareV1DevicestatusError> {
    let now = DocInstant::new(now.get()).map_err(|_| PrepareV1DevicestatusError::Clock)?;
    tokio::task::spawn_blocking(move || prepare_v1_devicestatus_post_sync(&bytes, now))
        .await
        .map_err(PrepareV1DevicestatusError::Join)?
}

fn parsed_object_or_array(value: Value) -> Result<Value, PipelineError> {
    match value {
        Value::Object(_) | Value::Array(_) => Ok(value),
        _ => Err(PipelineError::InvalidPayload {
            what: "devicestatus",
        }),
    }
}

fn post_documents(value: Value) -> Result<(Vec<Value>, bool), PrepareV1DevicestatusError> {
    match value {
        Value::Object(map) => Ok((vec![Value::Object(map)], false)),
        Value::Array(docs) => {
            if docs.len() > MAX_V1_WRITE_DOCUMENTS {
                return Err(PipelineError::TooManyDocuments {
                    what: "devicestatus records",
                }
                .into());
            }
            Ok((docs, true))
        }
        _ => Err(PipelineError::InvalidPayload {
            what: "devicestatus",
        }
        .into()),
    }
}

fn convert_batch(
    docs: Vec<Value>,
    now: DocInstant,
    array: bool,
) -> Result<Vec<V1DevicestatusDoc>, PrepareV1DevicestatusError> {
    let mut budget = MarkupBudget::per_request();
    let mut out = Vec::with_capacity(docs.len());
    for (i, doc) in docs.into_iter().enumerate() {
        let index = array.then_some(i);
        out.push(convert_one(doc, now, &mut budget, index)?);
    }
    Ok(out)
}

/// Per-document order: caps, sanitise, drop `utcOffset` and the server stamps, predBGs, typed fields, `original`.
fn convert_one(
    mut value: Value,
    now: DocInstant,
    budget: &mut MarkupBudget,
    doc: Option<usize>,
) -> Result<V1DevicestatusDoc, PrepareV1DevicestatusError> {
    check_document(&value).map_err(|cap| PipelineError::Cap { doc, cap })?;
    purify_document(&mut value, budget).map_err(|cap| PipelineError::Cap { doc, cap })?;
    let Value::Object(mut map) = value else {
        return Err(field_invalid_doc(doc).into());
    };
    map.shift_remove("utcOffset");
    map.shift_remove("srvModified");
    map.shift_remove("srvCreated");
    truncate_predbgs(&mut map);

    let id = parse_v1_id(map.get("_id"), doc)?;
    let (created_at, offset) = created_at_instant(map.get("created_at"), now, doc)?;
    let utc_offset = Some(offset);
    let validity = match strict_bool(map.get("isValid"), "isValid", doc)? {
        Some(false) => Validity::Deleted,
        Some(true) | None => Validity::Valid,
    };
    let device = strict_text::<1024>(map.get("device"), "device", doc)?;
    let identifier = strict_text::<1024>(map.get("identifier"), "identifier", doc)?;
    let subject = strict_text::<256>(map.get("subject"), "subject", doc)?;
    let modified_by = strict_text::<256>(map.get("modifiedBy"), "modifiedBy", doc)?;
    let app = strict_text::<1024>(map.get("app"), "app", doc)?;
    let is_read_only = strict_bool(map.get("isReadOnly"), "isReadOnly", doc)?;
    let read_only = strict_bool(map.get("readOnly"), "readOnly", doc)?;
    let readonly = strict_bool(map.get("readonly"), "readonly", doc)?;
    let uploader_battery = lenient_integer(map.get("uploaderBattery"), doc, "uploaderBattery");

    let uploader = object_at(&map, "uploader").map(|sub| UploaderValues {
        battery: lenient_integer(sub.get("battery"), doc, "uploader.battery"),
    });
    let pump = object_at(&map, "pump").map(|sub| {
        let battery_percent = object_map(sub.get("battery")).and_then(|battery| {
            lenient_integer(battery.get("percent"), doc, "pump.battery.percent")
        });
        PumpValues {
            reservoir: lenient_real(sub.get("reservoir"), doc, "pump.reservoir"),
            battery_percent,
            clock: lenient_instant(sub.get("clock"), doc, "pump.clock"),
        }
    });
    let loop_status = object_at(&map, "loop").map(|sub| {
        let iob = object_map(sub.get("iob"))
            .and_then(|iob| lenient_real(iob.get("iob"), doc, "loop.iob.iob"));
        let cob = object_map(sub.get("cob"))
            .and_then(|cob| lenient_real(cob.get("cob"), doc, "loop.cob.cob"));
        let (enacted, enacted_at) = match sub.get("enacted") {
            Some(Value::Object(enacted)) => (
                true,
                lenient_instant(enacted.get("timestamp"), doc, "loop.enacted.timestamp"),
            ),
            _ => (false, None),
        };
        LoopValues {
            iob,
            cob,
            enacted,
            enacted_at,
            failure_reason: lenient_text::<16384>(
                sub.get("failureReason"),
                doc,
                "loop.failureReason",
            ),
        }
    });
    let openaps = object_at(&map, "openaps").map(|sub| OpenapsValues {
        iob: openaps_iob(sub, doc),
    });
    let original =
        Original::check(map).map_err(|err| PrepareV1DevicestatusError::Original { doc, err })?;

    Ok(V1DevicestatusDoc {
        id,
        created_at,
        utc_offset,
        device: device.clone(),
        identifier,
        subject,
        modified_by,
        app,
        is_read_only,
        read_only,
        readonly,
        uploader_battery,
        values: DeviceStatusValues {
            recorded_at: created_at,
            utc_offset,
            device,
            uploader,
            pump,
            loop_status,
            openaps,
        },
        validity,
        original,
    })
}

fn field_invalid_doc(doc: Option<usize>) -> PipelineError {
    crate::pipeline::field::field_invalid(doc, "")
}

fn parse_v1_id(
    value: Option<&Value>,
    doc: Option<usize>,
) -> Result<Option<ObjectId>, PrepareV1DevicestatusError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => parse_object_id(text)
            .map(Some)
            .ok_or(PrepareV1DevicestatusError::InvalidId { doc }),
        Some(_) => Err(PrepareV1DevicestatusError::InvalidId { doc }),
    }
}

/// `created_at` and its zone, as treatments: missing, JS-falsy, a number or text without a zone → offset 0.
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

fn strict_text<const MAX: usize>(
    value: Option<&Value>,
    field: &str,
    doc: Option<usize>,
) -> Result<Option<BoundedText<MAX>>, PipelineError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(value) => {
            let Text(text) =
                cast_value::<Text<MAX>>(value).map_err(|reason| field_at(doc, field, reason))?;
            BoundedText::new(text)
                .map(Some)
                .map_err(|_| field_cast(doc, field, CastError::TooLong { max: MAX }))
        }
    }
}

fn strict_bool(
    value: Option<&Value>,
    field: &str,
    doc: Option<usize>,
) -> Result<Option<bool>, PipelineError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(value) => cast_value::<Bool>(value)
            .map(|Bool(v)| Some(v))
            .map_err(|reason| field_at(doc, field, reason)),
    }
}

/// KD-39: a failed typed-leaf cast becomes `None` and logs the field path, never the value.
fn lenient<T>(result: Result<T, Reason>, doc: Option<usize>, path: &'static str) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(reason) => {
            tracing::debug!(doc, path, reason = ?reason, "devicestatus typed leaf left empty");
            None
        }
    }
}

fn lenient_integer(value: Option<&Value>, doc: Option<usize>, path: &'static str) -> Option<i64> {
    match value {
        None | Some(Value::Null) => None,
        Some(value) => lenient(cast_value::<Integer>(value).map(|Integer(n)| n), doc, path),
    }
}

fn lenient_real(
    value: Option<&Value>,
    doc: Option<usize>,
    path: &'static str,
) -> Option<FiniteF64> {
    match value {
        None | Some(Value::Null) => None,
        Some(value) => lenient(cast_value::<Real>(value).map(|Real(n)| n), doc, path),
    }
}

fn lenient_instant(
    value: Option<&Value>,
    doc: Option<usize>,
    path: &'static str,
) -> Option<DocInstant> {
    match value {
        None | Some(Value::Null) => None,
        Some(value) => {
            let result = cast_value::<Instant>(value).and_then(|instant| {
                DocInstant::new(instant.0.at.get()).map_err(|_| Reason::Cast(CastError::OutOfRange))
            });
            lenient(result, doc, path)
        }
    }
}

fn lenient_text<const MAX: usize>(
    value: Option<&Value>,
    doc: Option<usize>,
    path: &'static str,
) -> Option<BoundedText<MAX>> {
    match value {
        None | Some(Value::Null) => None,
        Some(value) => {
            let result = cast_value::<Text<MAX>>(value).and_then(|Text(text)| {
                BoundedText::new(text).map_err(|_| Reason::Cast(CastError::TooLong { max: MAX }))
            });
            lenient(result, doc, path)
        }
    }
}

fn object_at<'a>(map: &'a Map<String, Value>, key: &str) -> Option<&'a Map<String, Value>> {
    object_map(map.get(key))
}

fn object_map(value: Option<&Value>) -> Option<&Map<String, Value>> {
    match value {
        Some(Value::Object(map)) => Some(map),
        _ => None,
    }
}

/// `openaps.iob.iob`, or `openaps.iob[0].iob` when `openaps.iob` is an array.
fn openaps_iob(openaps: &Map<String, Value>, doc: Option<usize>) -> Option<FiniteF64> {
    match openaps.get("iob") {
        Some(Value::Object(iob)) => lenient_real(iob.get("iob"), doc, "openaps.iob.iob"),
        Some(Value::Array(items)) => items
            .first()
            .and_then(Value::as_object)
            .and_then(|iob| lenient_real(iob.get("iob"), doc, "openaps.iob.iob")),
        _ => None,
    }
}

/// v1-devicestatus-023: keep the first 288 items of each named predBGs array.
fn truncate_predbgs(map: &mut Map<String, Value>) {
    let Some(Value::Object(openaps)) = map.get_mut("openaps") else {
        return;
    };
    for key in ["suggested", "enacted"] {
        let Some(Value::Object(node)) = openaps.get_mut(key) else {
            continue;
        };
        let Some(Value::Object(pred)) = node.get_mut("predBGs") else {
            continue;
        };
        for series in PREDBGS_KEYS {
            if let Some(Value::Array(items)) = pred.get_mut(series)
                && items.len() > PREDBGS_MAX
            {
                items.truncate(PREDBGS_MAX);
            }
        }
    }
}
