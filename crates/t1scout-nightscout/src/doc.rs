//! Shared Nightscout document pieces: a field as the client sent it, a stored `_id`, the v3 DELETE outcome, and the
//! number, date and `extra` rules every rendered document uses.

use serde::Deserialize;
use serde::Deserializer;
use serde_json::{Map, Number, Value};
use t1scout_core::number::FiniteF64;
use t1scout_core::text::{BoundedText, TextTooLong};

use crate::ids::parse_object_id;
use crate::pipeline::extra::is_credential_key;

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

/// JSON number of a stored REAL: an integral value with |x| <= 2^53 renders as an integer (`104`, not `104.0`; `-0` as
/// `0`), anything else as a float. Nightscout stores JS numbers, which have no integer/float split.
pub(crate) fn json_real(number: FiniteF64) -> Value {
    let x = number.get();
    const MAX_SAFE: f64 = 9_007_199_254_740_992.0;
    if x.fract() == 0.0 && x.abs() <= MAX_SAFE {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "integral finite REAL with |x| <= 2^53 fits i64"
        )]
        {
            Value::Number(Number::from(x as i64))
        }
    } else {
        Number::from_f64(x).map_or(Value::Null, Value::Number)
    }
}

/// Merges the unknown fields stored as `extra` JSON text into `map`; a key already in `map` (a modelled field) wins.
/// `token` and `secret` are skipped: rows stored before KD-97 may still hold them.
/// `level` names the document kind in the log line when the text is not an object.
pub(crate) fn merge_extra(map: &mut Map<String, Value>, extra: Option<&str>, level: &str) {
    let Some(text) = extra else {
        return;
    };
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(extra)) => {
            for (key, value) in extra {
                if !is_credential_key(&key) {
                    map.entry(key).or_insert(value);
                }
            }
        }
        _ => {
            debug_assert!(false, "stored extra is a JSON object");
            tracing::warn!(level, "stored extra is not a JSON object");
        }
    }
}

/// Inserts a field of a written document under `key`: a sent value rendered, a sent `null` as `null`, an absent
/// field omitted.
pub(crate) fn put<T>(
    map: &mut Map<String, Value>,
    key: &str,
    sent: &Sent<T>,
    render: impl FnOnce(&T) -> Value,
) {
    match sent {
        Sent::Absent => {}
        Sent::Null => {
            map.insert(key.to_owned(), Value::Null);
        }
        Sent::Value(value) => {
            map.insert(key.to_owned(), render(value));
        }
    }
}

/// Inserts a stored column under `key`; a NULL column (`None`) is omitted.
pub(crate) fn put_some(map: &mut Map<String, Value>, key: &str, value: Option<Value>) {
    if let Some(value) = value {
        map.insert(key.to_owned(), value);
    }
}

/// UTC ISO-8601 with millisecond precision, as JS `toISOString`: jiff's printer writes four-digit
/// years for `0..=9999` and the expanded form (`-009999-…`) for negative ones, and always `Z`.
/// [`DocInstant`] is inside jiff's timestamp range (KD-8).
pub(crate) fn iso_utc(ms: i64) -> String {
    let ts = match jiff::Timestamp::from_millisecond(ms) {
        Ok(ts) => ts,
        Err(_) => {
            debug_assert!(false, "DocInstant milliseconds are inside jiff's range");
            jiff::Timestamp::UNIX_EPOCH
        }
    };
    format!("{ts:.3}")
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use t1scout_core::time::DocInstant;

    use super::*;

    fn real(x: f64) -> FiniteF64 {
        FiniteF64::try_from(x).expect("finite")
    }

    #[test]
    fn iso_utc_doc_instant_min_uses_js_expanded_year() {
        assert_eq!(iso_utc(DocInstant::MIN), "-009999-01-02T01:59:59.000Z");
    }

    #[test]
    fn iso_utc_year_zero_has_four_digits() {
        assert_eq!(iso_utc(-62_167_219_200_000), "0000-01-01T00:00:00.000Z");
    }

    #[test]
    fn iso_utc_ordinary_date_keeps_milliseconds() {
        assert_eq!(iso_utc(1_768_464_000_123), "2026-01-15T08:00:00.123Z");
        assert_eq!(iso_utc(1_768_464_000_000), "2026-01-15T08:00:00.000Z");
    }

    #[test]
    fn json_real_integral_renders_as_integer() {
        assert_eq!(json_real(real(104.0)).to_string(), "104");
        assert_eq!(json_real(real(-0.0)).to_string(), "0");
        assert_eq!(json_real(real(-40.0)).to_string(), "-40");
    }

    #[test]
    fn json_real_fraction_renders_as_float() {
        assert_eq!(json_real(real(5.25)).to_string(), "5.25");
    }

    #[test]
    fn json_real_at_and_beyond_2_pow_53() {
        assert_eq!(
            json_real(real(9_007_199_254_740_992.0)).to_string(),
            "9007199254740992"
        );
        assert_eq!(
            json_real(real(-9_007_199_254_740_992.0)).to_string(),
            "-9007199254740992"
        );
        assert_eq!(
            json_real(real(18_014_398_509_481_984.0)),
            json!(18_014_398_509_481_984.0_f64)
        );
        assert!(json_real(real(18_014_398_509_481_984.0)).is_f64());
    }

    #[test]
    fn merge_extra_never_overrides_a_modelled_key() {
        let mut map = Map::new();
        map.insert("sgv".to_owned(), json!(104));
        merge_extra(&mut map, Some(r#"{"sgv":1,"mills":5}"#), "entry");
        assert_eq!(Value::Object(map), json!({"sgv": 104, "mills": 5}));
    }

    #[test]
    fn merge_extra_skips_stored_credentials() {
        let mut map = Map::new();
        map.insert("sgv".to_owned(), json!(104));
        let stored =
            r#"{"token":"tok-canary-537","xDripCustom":{"a":1},"secret":"sec-canary-537","z":2}"#;
        merge_extra(&mut map, Some(stored), "entry");
        assert_eq!(
            Value::Object(map),
            json!({"sgv": 104, "xDripCustom": {"a": 1}, "z": 2})
        );
    }
}
