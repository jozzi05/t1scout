//! Entries for the migration import (#203, docs/migration/documents.md): a source document converted to an entry
//! ([`convert`]), the stored rows for a set of `_id`s ([`find_stored`]), and the batched write ([`write_in`]).
//!
//! A conversion casts spellings and nothing more (mig-doc-001, mig-doc-005): no field is computed or defaulted, text
//! is not sanitised again (mig-src-005), and `_id` is never copied into `identifier` (mig-id-005).

use serde_json::{Map, Value};
use t1scout_core::clock::DriftWarner;
use t1scout_core::db::WriteTx;
use t1scout_core::entries::{self as core, Change, EntryKind, EntryValues, EntryWrite, Validity};
use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::text::BoundedText;
use t1scout_core::time::{DocInstant, EpochMillis, UtcOffsetMinutes};

use super::NsEntriesError;
use super::doc::{NsId, Sent};
use super::plan::{NsPatch, NsWrite, RowExtra, apply_direction};
use super::sql::{self, NsReplace};
use super::v1::V1EntryDto;
use crate::cast::{CastError, Integer, Text};
use crate::doc::StoredNsId;
use crate::pipeline::error::{FieldPath, PipelineError, Reason, deserialize_document};
use crate::pipeline::extra::{EXTRA_LIMITS, Extra, ExtraBudget};
use crate::pipeline::field::{cast_instant, cast_value, is_kd35_absent, sent_text};

/// One converted source document.
#[derive(Debug, PartialEq)]
pub(crate) struct ImportRow {
    ns_id: NsId,
    values: EntryValues,
    /// Every column `Set` ([`convert`] is its only constructor and names each one).
    ns: NsPatch,
    extra: Extra,
}

/// Why a document can't be stored. Names the field and the reason, never the value (mig-rep-030).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Uncastable {
    /// One of [`FIELDS`], or [`WHOLE_DOCUMENT`].
    pub(crate) field: &'static str,
    pub(crate) reason: UncastableReason,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum UncastableReason {
    /// The entry has no `date`, and the import computes none (mig-doc-005).
    Missing,
    Cast(CastError),
    /// A value the field can't hold, without a more exact reason.
    Invalid,
    /// The unknown fields exceed an `extra` cap (ADR 0006 §7).
    OverCap,
}

/// `field` of an [`Uncastable`] that no single modelled field causes.
pub(crate) const WHOLE_DOCUMENT: &str = "*";

/// The modelled fields a cast can fail on. Error paths are matched against this list, never copied, so text from the
/// source can't reach a report.
const FIELDS: [&str; 28] = [
    "date",
    "dateString",
    "sysTime",
    "utcOffset",
    "identifier",
    "type",
    "sgv",
    "mbg",
    "direction",
    "trend",
    "trendRate",
    "delta",
    "noise",
    "filtered",
    "unfiltered",
    "rssi",
    "device",
    "slope",
    "intercept",
    "scale",
    "isCalibration",
    "id",
    "app",
    "subject",
    "modifiedBy",
    "isReadOnly",
    "readOnly",
    "readonly",
];

/// Fields the engine handles itself: the identity, the source dates and the soft-delete flag. Never in `extra`.
const ENGINE_FIELDS: [&str; 4] = ["_id", "srvModified", "srvCreated", "isValid"];

/// Converts one source document to be stored under `id`. Pure and CPU-bound: call it off the runtime for a batch.
/// The caller has already run [`crate::pipeline::caps::check_document`] on the document.
///
/// `date` is required: absent, `null`, `""` or `0` is `Missing` (never "now" or 1970, and `dateString` does not stand
/// in for it). The same values are absent for `dateString` and `sysTime`.
pub(crate) fn convert(mut doc: Map<String, Value>, id: NsId) -> Result<ImportRow, Uncastable> {
    for field in ENGINE_FIELDS {
        doc.shift_remove(field);
    }
    let date = take_instant(&mut doc, "date")?.ok_or(Uncastable {
        field: "date",
        reason: UncastableReason::Missing,
    })?;
    let date_string = take_instant(&mut doc, "dateString")?;
    let sys_time = take_instant(&mut doc, "sysTime")?;
    let utc_offset = take_utc_offset(&mut doc)?;

    // Destructured without `..`: a new modelled field is a compile error here, not a value lost on import.
    let V1EntryDto {
        identifier,
        type_text,
        sgv,
        mbg,
        direction,
        trend,
        trend_rate,
        delta,
        noise,
        filtered,
        unfiltered,
        rssi,
        device,
        slope,
        intercept,
        scale,
        is_calibration,
        id: client_id,
        app,
        subject,
        modified_by,
        is_read_only,
        read_only,
        readonly,
        is_valid: _,
        extra,
    } = deserialize_document(Value::Object(doc), None).map_err(uncastable)?;
    let extra =
        Extra::check(extra, "", &mut ExtraBudget::new(&EXTRA_LIMITS)).map_err(|_| Uncastable {
            field: WHOLE_DOCUMENT,
            reason: UncastableReason::OverCap,
        })?;

    let type_text = text(type_text, "type")?;
    let sent_direction = sent_text(direction, "direction", None).map_err(uncastable)?;
    let (mut direction, mut direction_text) = (Change::Set(None), Change::Set(None));
    apply_direction(&sent_direction, &mut direction, &mut direction_text);

    Ok(ImportRow {
        ns_id: id,
        values: EntryValues {
            measured_at: date,
            utc_offset,
            kind: type_text
                .as_ref()
                .map(|t| EntryKind::from_type_text(t.as_str())),
            sgv_mgdl: sgv.into_option().map(|v| v.0),
            mbg_mgdl: mbg.into_option().map(|v| v.0),
            direction: match direction {
                Change::Set(direction) => direction,
                Change::Keep => None,
            },
            trend: trend.into_option().map(|v| v.0),
            trend_rate: trend_rate.into_option().map(|v| v.0),
            delta: delta.into_option().map(|v| v.0),
            noise: noise.into_option().map(|v| v.0),
            raw_filtered: filtered.into_option().map(|v| v.0),
            raw_unfiltered: unfiltered.into_option().map(|v| v.0),
            rssi: rssi.into_option().map(|v| v.0),
            device: text(device, "device")?,
            cal_slope: slope.into_option().map(|v| v.0),
            cal_intercept: intercept.into_option().map(|v| v.0),
            cal_scale: scale.into_option().map(|v| v.0),
            is_calibration: is_calibration.into_option().map(|v| v.0),
        },
        // No `..default()`: a column left at `Keep` would be written as NULL.
        ns: NsPatch {
            identifier: Change::Set(text(identifier, "identifier")?),
            subject: Change::Set(text(subject, "subject")?),
            modified_by: Change::Set(text(modified_by, "modifiedBy")?),
            app: Change::Set(text(app, "app")?),
            is_read_only: Change::Set(is_read_only.into_option().map(|v| v.0)),
            read_only: Change::Set(read_only.into_option().map(|v| v.0)),
            readonly: Change::Set(readonly.into_option().map(|v| v.0)),
            client_id: Change::Set(text(client_id, "id")?),
            type_text: Change::Set(type_text),
            sys_time_at: Change::Set(sys_time),
            date_string_at: Change::Set(date_string),
            direction_text,
        },
        extra,
    })
}

fn take_instant(
    doc: &mut Map<String, Value>,
    field: &'static str,
) -> Result<Option<DocInstant>, Uncastable> {
    match doc.shift_remove(field) {
        None | Some(Value::Null) => Ok(None),
        Some(value) if is_kd35_absent(&value) => Ok(None),
        Some(value) => cast_instant(&value, field, None)
            .map(|(at, _)| Some(at))
            .map_err(uncastable),
    }
}

fn take_utc_offset(doc: &mut Map<String, Value>) -> Result<Option<UtcOffsetMinutes>, Uncastable> {
    const FIELD: &str = "utcOffset";
    let Some(value) = doc.shift_remove(FIELD).filter(|value| !value.is_null()) else {
        return Ok(None);
    };
    let Integer(minutes) = cast_value(&value).map_err(|reason| Uncastable {
        field: FIELD,
        reason: reason.into(),
    })?;
    i16::try_from(minutes)
        .ok()
        .and_then(|minutes| UtcOffsetMinutes::new(minutes).ok())
        .map(Some)
        .ok_or(Uncastable {
            field: FIELD,
            reason: UncastableReason::Cast(CastError::OutOfRange),
        })
}

fn text<const MAX: usize>(
    sent: Sent<Text<MAX>>,
    field: &'static str,
) -> Result<Option<BoundedText<MAX>>, Uncastable> {
    sent_text(sent, field, None)
        .map(Sent::into_option)
        .map_err(uncastable)
}

impl From<Reason> for UncastableReason {
    fn from(reason: Reason) -> Self {
        match reason {
            Reason::Cast(err) => Self::Cast(err),
            Reason::Missing { .. } | Reason::Invalid => Self::Invalid,
        }
    }
}

pub(super) fn uncastable(err: PipelineError) -> Uncastable {
    match err {
        PipelineError::Field { path, reason } => Uncastable {
            field: field_name(&path),
            reason: reason.into(),
        },
        PipelineError::Syntax { .. }
        | PipelineError::BodyTooComplex
        | PipelineError::Cap { .. }
        | PipelineError::Extra { .. }
        | PipelineError::TooManyDocuments { .. }
        | PipelineError::InvalidPayload { .. } => Uncastable {
            field: WHOLE_DOCUMENT,
            reason: UncastableReason::Invalid,
        },
    }
}

fn field_name(path: &FieldPath) -> &'static str {
    let FieldPath::At(path) = path else {
        return WHOLE_DOCUMENT;
    };
    FIELDS
        .into_iter()
        .find(|field| field == path)
        .unwrap_or(WHOLE_DOCUMENT)
}

/// A stored entry found by `_id`.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub(crate) struct StoredId {
    /// The lookup key that found it.
    pub(crate) id_key: String,
    pub(crate) entry_id: CoreId,
    /// The `_id` as stored, with its kind.
    #[sqlx(flatten, try_from = "StoredNsId")]
    pub(crate) ns_id: NsId,
}

/// The stored rows whose `_id` has one of `keys` (distinct, from [`crate::ids::ns_id_lookup_key`]), in no particular
/// order; an unknown key is absent from the answer. One statement.
pub(crate) async fn find_stored(
    conn: &mut sqlx::SqliteConnection,
    keys: &[&str],
) -> Result<Vec<StoredId>, sqlx::Error> {
    sql::find_stored(conn, keys).await
}

/// Where a converted document goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Target {
    Insert,
    /// Replaces this stored entry whole, `_id` included (mig-id-014).
    Replace(CoreId),
}

/// Writes converted documents in the caller's transaction, batched, and returns each row's core id and stamp in input
/// order. Never commits. Replace targets are distinct; one that does not exist is `Missing`, and the caller rolls back.
///
/// Every row is written as valid and with t1scout's own dates. The caller **must** pass every returned id to
/// [`t1scout_core::import::restamp`] in the same transaction: that sets the source dates and the soft delete of an
/// `isValid: false` document. The transaction is an import one ([`WriteTx::set_import_audit`]).
pub(crate) async fn write_in(
    tx: &mut WriteTx,
    now: EpochMillis,
    warner: &DriftWarner,
    ids: &IdSource,
    rows: Vec<(Target, ImportRow)>,
) -> Result<Vec<(CoreId, EpochMillis)>, NsEntriesError> {
    let mut core_ids = Vec::with_capacity(rows.len());
    let mut core_writes = Vec::with_capacity(rows.len());
    let mut inserts = Vec::new();
    let mut replaces = Vec::new();
    for (target, row) in rows {
        let ImportRow {
            ns_id,
            values,
            ns: patch,
            extra,
        } = row;
        let validity = Validity::Valid;
        let id = match target {
            Target::Insert => {
                let id = ids.next_id();
                core_writes.push(EntryWrite::Insert {
                    id,
                    values,
                    validity,
                });
                inserts.push(NsWrite::Insert {
                    entry_id: id,
                    ns_id,
                    patch,
                    extra: RowExtra::Folded(extra),
                });
                id
            }
            Target::Replace(id) => {
                core_writes.push(EntryWrite::Replace {
                    id,
                    values,
                    validity,
                });
                replaces.push(NsReplace {
                    entry_id: id,
                    ns_id,
                    patch,
                    extra,
                });
                id
            }
        };
        core_ids.push(id);
    }
    let stamps = core::write(tx, now, warner, &core_writes).await?;
    sql::insert_rows(tx, &inserts, &[]).await?;
    sql::replace_rows(tx, &replaces).await?;
    Ok(core_ids.into_iter().zip(stamps).collect())
}
