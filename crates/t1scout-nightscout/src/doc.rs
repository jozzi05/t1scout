//! Shared Nightscout document pieces: a field as the client sent it, a stored `_id`, and the v3 DELETE outcome.

use serde::Deserialize;
use serde::Deserializer;
use t1scout_core::text::{BoundedText, TextTooLong};

use crate::ids::parse_object_id;

/// A field as the client sent it: needed for `$set` (a `null` clears) and for echoing the posted document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Sent<T> {
    #[default]
    Absent,
    Null,
    Value(T),
}

impl<T> Sent<T> {
    pub(crate) fn value(&self) -> Option<&T> {
        match self {
            Self::Value(v) => Some(v),
            Self::Absent | Self::Null => None,
        }
    }

    /// Same as [`Option::map`]: `Absent` and `Null` stay as they are.
    pub(crate) fn map<U>(self, f: impl FnOnce(T) -> U) -> Sent<U> {
        match self {
            Self::Absent => Sent::Absent,
            Self::Null => Sent::Null,
            Self::Value(v) => Sent::Value(f(v)),
        }
    }

    /// `Value` becomes `Some`; `Absent` and `Null` become `None`.
    pub(crate) fn into_option(self) -> Option<T> {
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
/// The Rust side of the `ns_*` `ns_id` and `id_kind` CHECKs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NsId {
    text: String,
    object_id: bool,
}

impl NsId {
    pub(crate) fn object(id: bson::oid::ObjectId) -> Self {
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

    /// Decode a stored `ns_id` + `id_kind`. A bad stored value is a decode error (`Db`, 500).
    pub(crate) fn stored(text: String, id_kind: i64) -> Result<Self, NsIdError> {
        match id_kind {
            0 => {
                let Some(oid) = parse_object_id(&text) else {
                    return Err(NsIdError::BadStored);
                };
                if oid.to_hex() != text {
                    return Err(NsIdError::BadStored);
                }
                Ok(Self::object(oid))
            }
            1 => Self::text(text).map_err(|_| NsIdError::BadStored),
            _ => Err(NsIdError::BadStored),
        }
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.text
    }

    pub(crate) fn id_kind(&self) -> i64 {
        if self.object_id { 0 } else { 1 }
    }
}

/// Stored `ns_id` + `id_kind` columns. Flattened by `FromRow` on `ns_*` rows.
#[derive(sqlx::FromRow)]
pub(crate) struct StoredNsId {
    ns_id: String,
    id_kind: i64,
}

impl TryFrom<StoredNsId> for NsId {
    type Error = NsIdError;

    fn try_from(stored: StoredNsId) -> Result<Self, Self::Error> {
        NsId::stored(stored.ns_id, stored.id_kind)
    }
}

/// Stored `ext_ns_id` + `ext_id_kind` columns. Shared by the ext_-aliased join rows.
#[derive(sqlx::FromRow)]
pub(crate) struct ExtStoredNsId {
    #[sqlx(rename = "ext_ns_id")]
    ns_id: String,
    #[sqlx(rename = "ext_id_kind")]
    id_kind: i64,
}

impl TryFrom<ExtStoredNsId> for NsId {
    type Error = NsIdError;

    fn try_from(stored: ExtStoredNsId) -> Result<Self, Self::Error> {
        NsId::stored(stored.ns_id, stored.id_kind)
    }
}

/// Outcome of a v3 DELETE. The route maps `NotFound` → 404, `ReadOnly` → 422, `Deleted(_)` → 200.
/// Entries and treatments share this type; there is no second enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum V3Delete {
    NotFound,
    ReadOnly,
    Deleted(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum NsIdError {
    #[error("an _id must not be empty")]
    Empty,
    #[error(transparent)]
    TooLong(TextTooLong),
    #[error("stored _id is not a valid Nightscout id")]
    BadStored,
}
