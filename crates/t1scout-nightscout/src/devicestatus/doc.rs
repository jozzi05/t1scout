//! The v1 device-status document as the write path hands it to the store, and what a write answers.

use bson::oid::ObjectId;
use t1scout_core::devicestatus::{DeviceStatus, DeviceStatusValues, Validity};
use t1scout_core::id::CoreId;
use t1scout_core::text::BoundedText;
use t1scout_core::time::{DocInstant, EpochMillis, UtcOffsetMinutes};

use super::original::Original;

/// One v1 device-status document after parse, caps, predBGs truncation and conversion.
#[derive(Debug, PartialEq)]
pub(crate) struct V1DevicestatusDoc {
    /// v1: 24-hex only. `None` when the client omitted `_id`.
    pub(crate) id: Option<ObjectId>,
    /// Missing `created_at` is already filled with now.
    pub(crate) created_at: DocInstant,
    pub(crate) utc_offset: Option<UtcOffsetMinutes>,
    pub(crate) device: Option<BoundedText<1024>>,
    pub(crate) identifier: Option<BoundedText<1024>>,
    pub(crate) subject: Option<BoundedText<256>>,
    pub(crate) modified_by: Option<BoundedText<256>>,
    pub(crate) app: Option<BoundedText<1024>>,
    pub(crate) is_read_only: Option<bool>,
    pub(crate) read_only: Option<bool>,
    pub(crate) readonly: Option<bool>,
    pub(crate) uploader_battery: Option<i64>,
    pub(crate) values: DeviceStatusValues,
    /// `isValid: false` → [`Validity::Deleted`]: stored soft-deleted (v1-query-090).
    pub(crate) validity: Validity,
    pub(crate) original: Original,
}

/// Per posted document, in request order. A skip still occupies a slot and reports the stored id.
#[derive(Debug)]
pub(crate) struct WrittenDevicestatus {
    pub(crate) doc: V1DevicestatusDoc,
    pub(crate) row: CoreId,
    pub(crate) ns_id: String,
    pub(crate) created: bool,
    pub(crate) modified_at: Option<EpochMillis>,
    pub(crate) server_created_at: Option<EpochMillis>,
}

/// The `ns_devicestatus` columns of a stored document; `original` as JSON text.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NsDevicestatusRow {
    pub(crate) ns_id: String,
    pub(crate) id_kind: i64,
    pub(crate) identifier: Option<String>,
    pub(crate) subject: Option<String>,
    pub(crate) modified_by: Option<String>,
    pub(crate) app: Option<String>,
    pub(crate) is_read_only: Option<bool>,
    pub(crate) read_only: Option<bool>,
    pub(crate) readonly: Option<bool>,
    pub(crate) uploader_battery: Option<i64>,
    pub(crate) original: String,
}

/// A stored device-status document: the core row and its Nightscout companion.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NsDevicestatus {
    pub(crate) core: DeviceStatus,
    pub(crate) ns: NsDevicestatusRow,
}
