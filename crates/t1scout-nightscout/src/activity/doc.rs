//! The v1 activity document the store writes, the write answer, and the stored Nightscout companion.

use bson::oid::ObjectId;
#[cfg(test)]
use t1scout_core::activity::Activity;
use t1scout_core::number::FiniteF64;
use t1scout_core::text::BoundedText;
use t1scout_core::time::DocInstant;

use crate::pipeline::extra::Extra;

/// One v1 activity after pipeline steps 1-7. Tests build it in this slice; 132c.4 fills it from JSON.
/// Unsent modelled fields are `None` and store as NULL (replace). `identifier` is unmodelled and stays in `extra`.
#[derive(Debug, PartialEq)]
pub(crate) struct V1ActivityDoc {
    /// `None` → the store assigns an ObjectId.
    pub(crate) id: Option<ObjectId>,
    /// Instant. A missing `created_at` is filled in 132c.4.
    pub(crate) created_at: DocInstant,
    /// Nightscout `type`.
    pub(crate) kind: Option<BoundedText<1024>>,
    pub(crate) bpm: Option<FiniteF64>,
    pub(crate) steps: Option<FiniteF64>,
    pub(crate) accuracy: Option<FiniteF64>,
    pub(crate) heartrate: Option<FiniteF64>,
    /// Nightscout `enteredBy`.
    pub(crate) author: Option<BoundedText<1024>>,
    /// `Some(false)` → `Validity::Deleted`.
    pub(crate) is_valid: Option<bool>,
    /// `identifier`, `timeStamp`, `class`, and every other unmodelled key. Already checked.
    pub(crate) extra: Extra,
}

/// Per posted document, in request order. 132c.4 inserts `ns_id` into the submitted JSON as `_id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WrittenActivity {
    /// Stored `_id` after this write.
    pub(crate) ns_id: String,
}

/// The `ns_activity` columns of a stored activity; `extra` as JSON text.
///
/// Decoded from columns named `ext_<col>`: the search extension (`query::NsActivityExt`) and the test-only match
/// lookup both select them under those names, so there is one decoder.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub(crate) struct NsActivityRow {
    #[sqlx(rename = "ext_ns_id")]
    pub(crate) ns_id: String,
    #[sqlx(rename = "ext_id_kind")]
    pub(crate) id_kind: i64,
    #[sqlx(rename = "ext_extra")]
    pub(crate) extra: Option<String>,
}

/// A stored activity: the core row and its Nightscout companion. Test helper only.
#[derive(Debug, Clone, PartialEq)]
#[cfg(test)]
pub(crate) struct NsActivity {
    pub(crate) core: Activity,
    pub(crate) ns: NsActivityRow,
}
