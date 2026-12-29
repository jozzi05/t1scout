//! The v1 treatment as the write path hands it to the store, and what a write answers.

use bson::oid::ObjectId;
use t1scout_core::glucose::{Glucose, GlucoseTargets};
use t1scout_core::id::CoreId;
use t1scout_core::number::FiniteF64;
use t1scout_core::text::BoundedText;
use t1scout_core::time::{DocInstant, EpochMillis, UtcOffsetMinutes};
use t1scout_core::treatments::Treatment;

use crate::doc::Sent;
use crate::pipeline::extra::Extra;

/// Which rule wrote this document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rule {
    Identifier,
    ObjectId,
    PreBolus,
    ClientIds,
    Amounts,
}

/// How a v1 document is matched. The conversion slice builds `PreBolusCompanion` documents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Dedup {
    #[default]
    Standard,
    PreBolusCompanion,
}

/// One v1 treatment after pipeline steps 1-7 (the v1 body conversion builds it; tests until then). Also the source of
/// the POST answer: the route renders `Sent::Value` fields, `Sent::Null` as null, then extra, then `_id` /
/// `srvModified` / `srvCreated`.
#[derive(Debug, PartialEq)]
pub(crate) struct V1TreatmentDoc {
    /// Standard documents follow rules 1/2/3/4. A preBolus companion matches time and type only.
    pub(crate) dedup: Dedup,
    /// After `V1Id` (v1-treatments-029): rule 2 target / inserted id.
    pub(crate) id: Option<ObjectId>,
    /// A UUID `_id` arrives here (v1-treatments-029).
    pub(crate) identifier: Sent<BoundedText<1024>>,
    /// Always set by v1 (v1-treatments-021…023).
    pub(crate) created_at: DocInstant,
    /// v1 prepareData always sets it; the preBolus companion does not.
    pub(crate) utc_offset: Option<UtcOffsetMinutes>,
    pub(crate) event_type: Sent<BoundedText<1024>>,
    // Dropped by v1 when falsy (v1-treatments-025), so never Null: plain Option.
    pub(crate) carbs: Option<FiniteF64>,
    pub(crate) insulin: Option<FiniteF64>,
    pub(crate) percent: Option<FiniteF64>,
    pub(crate) relative: Option<FiniteF64>,
    pub(crate) duration: Option<FiniteF64>,
    pub(crate) absolute: Option<FiniteF64>,
    pub(crate) glucose: Option<Glucose>,
    pub(crate) targets: Option<GlucoseTargets>,
    pub(crate) pre_bolus: Option<FiniteF64>,
    pub(crate) notes: Option<BoundedText<16384>>,
    // Kept as sent (null echoed).
    pub(crate) fat: Sent<FiniteF64>,
    pub(crate) protein: Sent<FiniteF64>,
    pub(crate) rate: Sent<FiniteF64>,
    pub(crate) entered_by: Sent<BoundedText<1024>>,
    pub(crate) glucose_type: Sent<BoundedText<1024>>,
    pub(crate) units: Sent<BoundedText<1024>>,
    pub(crate) profile: Sent<BoundedText<256>>,
    pub(crate) sync_identifier: Sent<BoundedText<1024>>,
    pub(crate) client_id: Sent<BoundedText<1024>>,
    pub(crate) uuid: Sent<BoundedText<1024>>,
    pub(crate) nsclient_id: Sent<BoundedText<1024>>,
    pub(crate) pump_id: Sent<i64>,
    pub(crate) pump_serial: Sent<BoundedText<1024>>,
    pub(crate) pump_type: Sent<BoundedText<1024>>,
    pub(crate) profile_plugin: Sent<BoundedText<1024>>,
    pub(crate) date: Sent<DocInstant>,
    pub(crate) is_announcement: Sent<bool>,
    pub(crate) app: Sent<BoundedText<1024>>,
    pub(crate) subject: Sent<BoundedText<256>>,
    pub(crate) modified_by: Sent<BoundedText<256>>,
    pub(crate) is_read_only: Sent<bool>,
    pub(crate) read_only: Sent<bool>,
    pub(crate) readonly: Sent<bool>,
    pub(crate) is_valid: Sent<bool>,
    /// Unknown fields, checked. Not `Clone`.
    pub(crate) extra: Extra,
}

/// Per posted document, in request order.
#[derive(Debug)]
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "read by the v1 treatments route")
)]
pub(crate) struct WrittenTreatment {
    pub(crate) doc: V1TreatmentDoc,
    pub(crate) row: CoreId,
    /// The row's `_id` after this document (the route decides whether to show it).
    pub(crate) ns_id: String,
    pub(crate) rule: Rule,
    pub(crate) created: bool,
    /// After the carry; echoed in the answer.
    pub(crate) identifier: Option<String>,
    /// The row's stamp (documents hitting one row share it).
    pub(crate) modified_at: EpochMillis,
    /// The row's stored `srvCreated` for every document.
    pub(crate) server_created_at: Option<EpochMillis>,
}

/// The `ns_treatments` columns of a stored treatment; `extra` as JSON text.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NsTreatmentRow {
    pub(crate) ns_id: String,
    pub(crate) id_kind: i64,
    pub(crate) identifier: Option<String>,
    pub(crate) subject: Option<String>,
    pub(crate) modified_by: Option<String>,
    pub(crate) app: Option<String>,
    pub(crate) is_read_only: Option<bool>,
    pub(crate) read_only: Option<bool>,
    pub(crate) readonly: Option<bool>,
    pub(crate) sync_identifier: Option<String>,
    pub(crate) client_id: Option<String>,
    pub(crate) client_uuid: Option<String>,
    pub(crate) nsclient_id: Option<String>,
    pub(crate) client_ids_numeric: i64,
    pub(crate) pump_id: Option<i64>,
    pub(crate) pump_serial: Option<String>,
    pub(crate) pump_type: Option<String>,
    pub(crate) profile_plugin: Option<String>,
    pub(crate) is_announcement: Option<bool>,
    pub(crate) date_at: Option<EpochMillis>,
    pub(crate) units_text: Option<String>,
    pub(crate) pre_bolus_min: Option<f64>,
    pub(crate) extra: Option<String>,
}

/// A stored treatment: the core row and its Nightscout companion.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NsTreatment {
    pub(crate) core: Treatment,
    pub(crate) ns: NsTreatmentRow,
}

/// Identifying / dedup hit: the core row and the Nightscout identifying columns.
/// Whole `extra` is not loaded. A stored `identifier` of `""` is present, so the row is never a
/// v3-doc-004 (b) or (c) target (`identifier IS NULL` only).
///
/// v3-doc-072 immutable fields come from:
/// - `date` → `ns.date_at`
/// - `utcOffset` → `core.values.utc_offset` (`utc_offset_min`)
/// - `eventType` → `core.values.event_type`
/// - `created_at` → `core.values.occurred_at`
/// - `device` → `ns.device` (`extra -> '$.device'`)
/// - `app` / `subject` / `modifiedBy` → the matching `ns` column, or `ns.extra_app` /
///   `ns.extra_subject` / `ns.extra_modified_by` when the column is NULL (KD-63)
///
/// `ns.date` / `ns.utc_offset` / `ns.event_type` are the `extra` copies (only set when the sent
/// value did not fit the typed column). They are not the primary values of those fields.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct IdentifyingTreatment {
    pub(crate) core: Treatment,
    pub(crate) ns: super::sql::IdentifyingRow,
}

/// Query-engine extension row. `None` when the core treatment has no `ns_treatments` companion.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NsJoinRow(pub(crate) Option<NsTreatmentRow>);
