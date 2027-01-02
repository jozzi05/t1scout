//! Shared v1 document-preparation helpers: JS-falsy checks, instant casts, `[i].field` errors, and
//! the write clock plus site units.

use serde::de::DeserializeOwned;
use serde_json::Value;
use t1scout_core::glucose::GlucoseUnit;
use t1scout_core::text::BoundedText;
use t1scout_core::time::{DocInstant, UtcOffsetMinutes};

use crate::cast::{CastError, Instant, Text};
use crate::doc::Sent;
use crate::pipeline::error::{FieldPath, PipelineError, Reason, cap_text};

/// Clock and site display units at write time (ADR 0006 §5). `None` until the site units are set (KD-91, KD-92).
#[derive(Debug, Clone, Copy)]
pub(crate) struct V1WriteCtx {
    pub now: DocInstant,
    pub site_units: Option<GlucoseUnit>,
}

/// JS `!value`: `null`, `false`, `""`, and numbers whose `as_f64()` is `0.0` (`0`, `-0`, `0.0`).
/// Arrays, objects, `true` and `0.4` are truthy.
pub(crate) fn js_falsy(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => true,
        Value::String(text) => text.is_empty(),
        Value::Number(number) => js_falsy_number(number),
        _ => false,
    }
}

/// JS-falsy number only. Entries KD-35 uses this, not full [`js_falsy`] (`false` on `date` stays 400).
pub(crate) fn js_falsy_number(number: &serde_json::Number) -> bool {
    number.as_f64() == Some(0.0)
}

/// KD-35 absent `date` (entries and treatments): `""` and numbers whose `as_f64()` is `0.0`
/// (`0`, `-0`, `0.0`). `0.4` is not falsy, and `false` is not absent (it stays a 400).
pub(crate) fn is_kd35_absent(value: &Value) -> bool {
    match value {
        Value::String(text) => text.is_empty(),
        Value::Number(number) => js_falsy_number(number),
        _ => false,
    }
}

/// Deserialise one JSON value as `T`; serde errors map through [`Reason::from_message`].
pub(crate) fn cast_value<T: DeserializeOwned>(value: &Value) -> Result<T, Reason> {
    T::deserialize(value).map_err(|err| Reason::from_message(&err.to_string()))
}

/// Cast [`Instant`], then [`DocInstant::new`]. Returns the offset [`Instant`] recorded (`None` for
/// numbers and offset-less ISO). A parsed instant outside [`DocInstant`] is [`CastError::OutOfRange`].
pub(crate) fn cast_instant(
    value: &Value,
    field: &str,
    doc: Option<usize>,
) -> Result<(DocInstant, Option<UtcOffsetMinutes>), PipelineError> {
    let instant: Instant = cast_value(value).map_err(|reason| field_at(doc, field, reason))?;
    let at = DocInstant::new(instant.0.at.get())
        .map_err(|_| field_cast(doc, field, CastError::OutOfRange))?;
    Ok((at, instant.0.offset))
}

/// [`cast_instant`] for an optional field; a missing value answers "expected a date".
pub(crate) fn instant_field(
    value: Option<&Value>,
    doc: Option<usize>,
    path: &str,
) -> Result<(DocInstant, Option<UtcOffsetMinutes>), PipelineError> {
    let Some(value) = value else {
        return Err(field_cast(doc, path, CastError::NotADate));
    };
    cast_instant(value, path, doc)
}

/// Same `[i].` prefix and [`cap_text`] rule as [`crate::pipeline::error::deserialize_document`] for a
/// non-empty path. Empty path → `[i]` or the document.
pub(crate) fn field_at(doc: Option<usize>, path: &str, reason: Reason) -> PipelineError {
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

pub(crate) fn field_cast(doc: Option<usize>, path: &str, err: CastError) -> PipelineError {
    field_at(doc, path, Reason::Cast(err))
}

pub(crate) fn field_invalid(doc: Option<usize>, path: &str) -> PipelineError {
    field_at(doc, path, Reason::Invalid)
}

/// `Text<MAX>` → `BoundedText<MAX>`. The `Text<MAX>` cast already enforces the cap.
pub(crate) fn sent_text<const MAX: usize>(
    sent: Sent<Text<MAX>>,
    field: &str,
    doc: Option<usize>,
) -> Result<Sent<BoundedText<MAX>>, PipelineError> {
    match sent {
        Sent::Absent => Ok(Sent::Absent),
        Sent::Null => Ok(Sent::Null),
        Sent::Value(Text(text)) => BoundedText::new(text)
            .map(Sent::Value)
            .map_err(|_| field_cast(doc, field, CastError::TooLong { max: MAX })),
    }
}

#[cfg(test)]
#[path = "field_tests.rs"]
mod field_tests;
