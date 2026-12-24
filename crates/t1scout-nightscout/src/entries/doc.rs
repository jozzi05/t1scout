//! The v1 entry as the write path hands it to the store, the ids it is stored under, and what a write answers.

use bson::oid::ObjectId;
use serde::Deserialize;
use serde::Deserializer;
use t1scout_core::entries::{Change, Entry};
use t1scout_core::id::CoreId;
use t1scout_core::number::FiniteF64;
use t1scout_core::text::{BoundedText, TextTooLong};
use t1scout_core::time::{DocInstant, EpochMillis, UtcOffsetMinutes};

use crate::pipeline::extra::Extra;

/// A field as the client sent it: needed for `$set` (v1-entries-052, a `null` clears) and for echoing the posted
/// document (v1-entries-055).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Sent<T> {
    #[default]
    Absent,
    Null,
    Value(T),
}

impl<T: Clone> Sent<T> {
    /// Folds this field into a `$set`: `Absent` keeps what `into` holds, `Null` sets NULL, a value sets it.
    pub(crate) fn apply(&self, into: &mut Change<Option<T>>) {
        match self {
            Self::Absent => {}
            Self::Null => *into = Change::Set(None),
            Self::Value(v) => *into = Change::Set(Some(v.clone())),
        }
    }

    pub(crate) fn value(&self) -> Option<&T> {
        match self {
            Self::Value(v) => Some(v),
            Self::Absent | Self::Null => None,
        }
    }
}

/// JSON `null` → `Null`, any other value → `Value(T::deserialize)`, missing field → `Absent` via
/// `#[serde(default)]` on the DTO field. Every `Sent` DTO field MUST carry `#[serde(default)]`;
/// without it a missing key deserialises as `Null`, not `Absent`. Implemented as
/// `Option::<T>::deserialize` mapped to `Null`/`Value`. No hand-written visitor. `T` is a cast
/// adapter (`Real`, `Integer`, `Bool`, `Text<MAX>`). `date` / `dateString` are not DTO fields, so
/// `T` is never `Instant`.
impl<'de, T: Deserialize<'de>> Deserialize<'de> for Sent<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match Option::<T>::deserialize(deserializer)? {
            None => Ok(Self::Null),
            Some(value) => Ok(Self::Value(value)),
        }
    }
}

/// A Nightscout `_id` as stored: an ObjectId as lowercase hex (`id_kind` 0), anything else as sent (`id_kind` 1).
/// The Rust side of `ns_entries`' `ns_id` and `id_kind` CHECKs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NsId {
    text: String,
    object_id: bool,
}

impl NsId {
    pub(crate) fn object(id: ObjectId) -> Self {
        Self {
            text: id.to_hex(),
            object_id: true,
        }
    }

    /// A string `_id` (v3, imports): non-empty and at most 1 024 characters. A leading NUL is fine: the CHECK is
    /// `ns_id <> ''`, not `length(ns_id) >= 1` (SQLite's `length()` stops at a NUL).
    pub(crate) fn text(text: String) -> Result<Self, NsIdError> {
        if text.is_empty() {
            return Err(NsIdError::Empty);
        }
        let text = BoundedText::<1024>::new(text).map_err(NsIdError::TooLong)?;
        Ok(Self {
            text: text.as_str().to_owned(),
            object_id: false,
        })
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.text
    }

    pub(crate) fn id_kind(&self) -> i64 {
        if self.object_id { 0 } else { 1 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum NsIdError {
    #[error("an _id must not be empty")]
    Empty,
    #[error(transparent)]
    TooLong(TextTooLong),
}

/// One v1 entry after write-pipeline steps 1-7 (built by the v1 body conversion; by tests until then), with the
/// server-computed fields (`sysTime`, normalised `dateString`, `utcOffset`) applied.
///
/// It is also the source of the POST answer (v1-entries-055): the route renders every `Sent::Value` under its
/// Nightscout name, every `Sent::Null` as `null`, omits `Absent`, then the unknown fields of `extra`, then `_id`,
/// `srvModified` and `srvCreated` from [`WrittenEntry`]. That is why `type` and `direction` keep their exact text.
#[derive(Debug, PartialEq)]
pub(crate) struct V1EntryDoc {
    /// Client `_id` after v1-entries-054. Key path: ignored; untyped: selects the row to update.
    pub(crate) id: Option<ObjectId>,
    pub(crate) identifier: Sent<BoundedText<1024>>,
    pub(crate) type_text: Sent<BoundedText<1024>>,
    /// Always set by v1 (`dateString`, else `date`, else now).
    pub(crate) sys_time: DocInstant,
    pub(crate) date: Sent<DocInstant>,
    pub(crate) date_string: Sent<DocInstant>,
    pub(crate) utc_offset: Sent<UtcOffsetMinutes>,
    pub(crate) sgv: Sent<FiniteF64>,
    pub(crate) mbg: Sent<FiniteF64>,
    pub(crate) direction: Sent<BoundedText<1024>>,
    pub(crate) trend: Sent<i64>,
    pub(crate) trend_rate: Sent<FiniteF64>,
    pub(crate) delta: Sent<FiniteF64>,
    pub(crate) noise: Sent<i64>,
    pub(crate) filtered: Sent<FiniteF64>,
    pub(crate) unfiltered: Sent<FiniteF64>,
    pub(crate) rssi: Sent<i64>,
    pub(crate) device: Sent<BoundedText<1024>>,
    pub(crate) slope: Sent<FiniteF64>,
    pub(crate) intercept: Sent<FiniteF64>,
    pub(crate) scale: Sent<FiniteF64>,
    pub(crate) is_calibration: Sent<bool>,
    /// `id` (Trio).
    pub(crate) client_id: Sent<BoundedText<1024>>,
    pub(crate) app: Sent<BoundedText<1024>>,
    pub(crate) subject: Sent<BoundedText<256>>,
    pub(crate) modified_by: Sent<BoundedText<256>>,
    pub(crate) is_read_only: Sent<bool>,
    pub(crate) read_only: Sent<bool>,
    pub(crate) readonly: Sent<bool>,
    pub(crate) is_valid: Sent<bool>,
    /// Unknown fields, checked.
    pub(crate) extra: Extra,
}

impl V1EntryDoc {
    /// Upstream's `doc.sysTime && doc.type` (`lib/server/entries.js:309` at `c6a0d8e`): `sysTime` is always set by
    /// v1, so a doc is keyed when its `type` is a non-empty string. `""`, `null` and a missing type are untyped.
    pub(crate) fn key_type(&self) -> Option<&str> {
        self.type_text
            .value()
            .map(BoundedText::as_str)
            .filter(|t| !t.is_empty())
    }
}

/// Per posted document, in request order (v1-entries-055): the posted document handed back plus the server fields.
#[derive(Debug)]
pub(crate) struct WrittenEntry {
    pub(crate) doc: V1EntryDoc,
    pub(crate) row: CoreId,
    /// The stored `_id` text (a merge answers the stored row's id, v1-entries-052).
    pub(crate) ns_id: String,
    pub(crate) created: bool,
    /// The row's stamp; documents of one request that hit one row share it.
    pub(crate) modified_at: EpochMillis,
    /// `Some(stamp)` only for the document that inserted the row.
    pub(crate) server_created_at: Option<EpochMillis>,
}

/// The `ns_entries` columns of a stored entry; `extra` as JSON text.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NsEntryRow {
    pub(crate) ns_id: String,
    pub(crate) object_id: bool,
    pub(crate) identifier: Option<String>,
    pub(crate) subject: Option<String>,
    pub(crate) modified_by: Option<String>,
    pub(crate) app: Option<String>,
    pub(crate) is_read_only: Option<bool>,
    pub(crate) read_only: Option<bool>,
    pub(crate) readonly: Option<bool>,
    pub(crate) client_id: Option<String>,
    pub(crate) type_text: Option<String>,
    pub(crate) sys_time_at: Option<EpochMillis>,
    pub(crate) date_string_at: Option<EpochMillis>,
    pub(crate) direction_text: Option<String>,
    pub(crate) extra: Option<String>,
}

/// A stored entry: the core row and its Nightscout companion.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NsEntry {
    pub(crate) core: Entry,
    pub(crate) ns: NsEntryRow,
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;
    use serde_json::{Map, Value, json};

    use super::Sent;
    use crate::cast::Real;

    /// DTO shape: missing → `Absent` via `#[serde(default)]`; unknown keys land in `extra`.
    #[derive(Debug, Deserialize)]
    struct Wrap {
        #[serde(default)]
        f: Sent<Real>,
        #[serde(flatten)]
        extra: Map<String, Value>,
    }

    fn wrap(value: Value) -> Wrap {
        Wrap::deserialize(&value).expect("wrap")
    }

    #[test]
    fn a68_sent_real_missing_is_absent() {
        let got = wrap(json!({}));
        assert_eq!(got.f, Sent::Absent);
        assert!(got.extra.is_empty());
    }

    #[test]
    fn a69_sent_real_null_is_null() {
        let got = wrap(json!({"f": null}));
        assert_eq!(got.f, Sent::Null);
    }

    #[test]
    fn a70_sent_real_number_is_value() {
        let got = wrap(json!({"f": 120}));
        let Sent::Value(real) = got.f else {
            panic!("expected Value, got {:?}", got.f);
        };
        assert_eq!(real.0.get(), 120.0);
    }

    #[test]
    fn a71_sent_real_text_keeps_cast_error() {
        let err = Wrap::deserialize(&json!({"f": "x"})).expect_err("text is not a number");
        let message = err.to_string();
        assert_eq!(message, "expected a number");
        assert!(!message.contains("\"x\""), "{message}");
    }
}
