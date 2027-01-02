//! Stored Nightscout food rows and the already-prepared write document.

use serde_json::Value;
use t1scout_core::food::{Food, FoodValues, Validity};
use t1scout_core::id::CoreId;
use t1scout_core::text::BoundedText;
use t1scout_core::time::{DocInstant, EpochMillis};

use crate::doc::{ExtStoredNsId, NsId};
use crate::pipeline::extra::Extra;

/// Read / DELETE hit: Nightscout columns plus the core row and the whole `extra` document.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct StoredFood {
    pub core: Food,
    pub ns_id: NsId,
    pub identifier: Option<String>,
    pub date_at: Option<DocInstant>,
    pub app: Option<String>,
    pub subject: Option<String>,
    pub modified_by: Option<String>,
    pub is_read_only: Option<bool>,
    pub read_only: Option<bool>,
    pub readonly: Option<bool>,
    pub extra: Option<Value>,
}

/// Identifying / dedup hit: Nightscout columns, selected `extra` paths, and the core row.
/// Whole `extra` is not loaded. `extra_app` / `extra_subject` / `extra_modified_by` hold a KD-63
/// non-string value when the column is NULL.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct IdentifyingFood {
    pub core: Food,
    pub food_id: CoreId,
    pub ns_id: NsId,
    pub identifier: Option<String>,
    pub date_at: Option<DocInstant>,
    pub app: Option<String>,
    pub subject: Option<String>,
    pub modified_by: Option<String>,
    pub is_read_only: Option<bool>,
    pub read_only: Option<bool>,
    pub readonly: Option<bool>,
    pub date: Option<Value>,
    pub utc_offset: Option<Value>,
    pub event_type: Option<Value>,
    pub device: Option<Value>,
    pub extra_app: Option<Value>,
    pub extra_subject: Option<Value>,
    pub extra_modified_by: Option<Value>,
}

/// Already prepared: no JSON validation or cap checks under `BEGIN IMMEDIATE`.
/// Text fields are already [`BoundedText`] / length-capped. `extra` is [`Extra::check`] output.
#[derive(Debug)]
pub(crate) struct FoodDoc {
    pub values: FoodValues,
    pub validity: Validity,
    pub identifier: Option<BoundedText<1024>>,
    pub date_at: Option<DocInstant>,
    pub app: Option<BoundedText<1024>>,
    pub subject: Option<BoundedText<256>>,
    pub modified_by: Option<BoundedText<256>>,
    pub is_read_only: Option<bool>,
    pub read_only: Option<bool>,
    pub readonly: Option<bool>,
    pub extra: Extra,
}

/// Per written row. `identifier` for a later 201 body is the posted / path identifier the caller already holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FoodWrittenNs {
    pub core_id: CoreId,
    pub ns_id: NsId,
    pub stamp: EpochMillis,
    pub server_created_at: Option<EpochMillis>,
}

/// The `ns_food` columns of a stored food; `extra` as a JSON value. Render it only through `doc::merge_extra`,
/// which skips `token` / `secret` left in rows stored before KD-97.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub(crate) struct NsFoodRow {
    #[sqlx(flatten, try_from = "ExtStoredNsId")]
    pub ns_id: NsId,
    #[sqlx(rename = "ext_identifier")]
    pub identifier: Option<String>,
    #[sqlx(rename = "ext_date_at")]
    pub date_at: Option<DocInstant>,
    #[sqlx(rename = "ext_app")]
    pub app: Option<String>,
    #[sqlx(rename = "ext_subject")]
    pub subject: Option<String>,
    #[sqlx(rename = "ext_modified_by")]
    pub modified_by: Option<String>,
    #[sqlx(rename = "ext_is_read_only")]
    pub is_read_only: Option<bool>,
    #[sqlx(rename = "ext_read_only")]
    pub read_only: Option<bool>,
    #[sqlx(rename = "ext_readonly")]
    pub readonly: Option<bool>,
    #[sqlx(rename = "ext_extra")]
    pub extra: Option<Value>,
}

/// Query-engine extension row. `None` when the core food has no `ns_food` companion.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NsFoodJoinRow(pub(crate) Option<NsFoodRow>);
