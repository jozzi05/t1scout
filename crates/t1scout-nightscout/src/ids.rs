//! Nightscout ids: ObjectId `_id`s and v3 identifiers (ADR 0006 §2, §6; v3-common-052).

use std::borrow::Cow;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use bson::oid::ObjectId;
use serde_json::Value;
use t1scout_core::text::{BoundedText, TextTooLong};
use t1scout_core::time::EpochMillis;
use uuid::Uuid;

use crate::doc::Sent;

/// Namespace of v3 computed identifiers: the 16 ASCII bytes "NightscoutRocks!" (v3-common-052).
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v3 entries routes")
)]
pub(crate) const NIGHTSCOUT_NAMESPACE: Uuid = Uuid::from_bytes(*b"NightscoutRocks!");

/// `device` as JavaScript string concatenation renders it: a missing field is "undefined", null is "null".
/// Non-string, non-null devices (numbers, objects) are rejected by the write DTO.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v3 entries routes")
)]
pub(crate) enum JsDevice<'a> {
    Undefined,
    Null,
    Text(&'a str),
}

/// Where new Nightscout ObjectIds come from.
#[derive(Debug, Clone)]
pub(crate) enum NsIdSource {
    /// `ObjectId::new()`.
    System,
    /// Tests: timestamp `seconds`, counter in the low 3 bytes. The counter wraps at 2^24.
    #[cfg_attr(not(test), expect(dead_code, reason = "tests build sequence ids"))]
    Sequence {
        seconds: u32,
        counter: Arc<AtomicU32>,
    },
}

impl NsIdSource {
    /// Deterministic ids for tests: timestamp `seconds`, counter starting at `start`. The counter is 3 bytes in an
    /// ObjectId, so it wraps at 2^24 (`fetch_add` wrapping, low 3 bytes taken).
    #[cfg_attr(not(test), expect(dead_code, reason = "tests build sequence ids"))]
    pub(crate) fn sequence(seconds: u32, start: u32) -> Self {
        Self::Sequence {
            seconds,
            counter: Arc::new(AtomicU32::new(start)),
        }
    }

    pub(crate) fn next_object_id(&self) -> ObjectId {
        match self {
            Self::System => ObjectId::new(),
            Self::Sequence { seconds, counter } => {
                let n = counter.fetch_add(1, Ordering::Relaxed);
                let [_, b1, b2, b3] = n.to_be_bytes();
                ObjectId::from_parts(*seconds, [0; 5], [b1, b2, b3])
            }
        }
    }
}

/// Client `_id` text → ObjectId. `ObjectId::parse_str`'s error names the offending character and index, i.e. echoes
/// input, so it is mapped to `None` here and the caller answers a fixed message. Accepts upper- and lowercase hex;
/// case rules for stored ids belong to the write path.
pub(crate) fn parse_object_id(s: &str) -> Option<ObjectId> {
    ObjectId::parse_str(s).ok()
}

/// `ns_entries.ns_id_match` in Rust: lowercase when 24 ASCII hex characters, else unchanged (ADR 0006 §2 "one id").
pub(crate) fn ns_id_lookup_key(id: &str) -> Cow<'_, str> {
    if id.len() == 24 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
        Cow::Owned(id.to_ascii_lowercase())
    } else {
        Cow::Borrowed(id)
    }
}

/// v1-query-071 UUID form: 8-4-4-4-12 hex, either case, anchored at both ends, no trailing newline.
/// The length guard leaves only the hyphenated form (`Uuid::try_parse` also accepts simple, braced
/// and urn forms).
pub(crate) fn is_uuid(s: &str) -> bool {
    s.len() == 36 && Uuid::try_parse(s).is_ok()
}

/// Client `_id` as v1 treatments (and entries) send it, before [`V1Id::from_sent`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SentId {
    Absent,
    Null,
    Text(String),
    /// `{"$oid": hex}`.
    Oid(String),
    Other,
}

impl SentId {
    /// JSON `_id` as posted: missing, `null`, a string, `{"$oid": hex}`, or any other value.
    pub(crate) fn from_json(value: Option<Value>) -> Self {
        match value {
            None => Self::Absent,
            Some(Value::Null) => Self::Null,
            Some(Value::String(text)) => Self::Text(text),
            Some(Value::Object(map)) if map.len() == 1 => match map.get("$oid") {
                Some(Value::String(hex)) => Self::Oid(hex.clone()),
                _ => Self::Other,
            },
            Some(_) => Self::Other,
        }
    }
}

/// v1 `_id` normalisation (v1-treatments-029): 24-hex → ObjectId; any other non-empty string is dropped and
/// moved to `identifier` when that is absent, null or `""`.
pub(crate) struct V1Id;

impl V1Id {
    /// Pure. `TextTooLong` only when the string would be moved into `identifier`. An over-long string next to a
    /// non-empty identifier is dropped. A non-hex `Oid` is dropped and never moved.
    pub(crate) fn from_sent(
        id: SentId,
        identifier: &mut Sent<BoundedText<1024>>,
    ) -> Result<Option<ObjectId>, TextTooLong> {
        match id {
            SentId::Text(text)
                if text.len() == 24 && text.bytes().all(|b| b.is_ascii_hexdigit()) =>
            {
                Ok(parse_object_id(&text))
            }
            SentId::Text(text) if !text.is_empty() => {
                if identifier_is_falsy(identifier) {
                    let bounded = BoundedText::<1024>::new(text)?;
                    *identifier = Sent::Value(bounded);
                }
                Ok(None)
            }
            SentId::Oid(hex) => Ok(parse_object_id(&hex)),
            SentId::Absent | SentId::Null | SentId::Text(_) | SentId::Other => Ok(None),
        }
    }
}

fn identifier_is_falsy(identifier: &Sent<BoundedText<1024>>) -> bool {
    match identifier {
        Sent::Absent | Sent::Null => true,
        Sent::Value(v) => v.as_str().is_empty(),
    }
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v3 entries routes")
)]
/// UUID v5 of "<device>_<date>" plus "_<eventType>" when eventType is truthy, i.e. non-empty.
/// `date` is the normalised `date` (after the write purifier and date normalisation).
pub(crate) fn v3_identifier(
    device: JsDevice<'_>,
    date: EpochMillis,
    event_type: Option<&str>,
) -> Uuid {
    let device = match device {
        JsDevice::Undefined => "undefined",
        JsDevice::Null => "null",
        JsDevice::Text(text) => text,
    };
    let mut name = format!("{device}_{}", date.get());
    if let Some(event_type) = event_type.filter(|s| !s.is_empty()) {
        name.push('_');
        name.push_str(event_type);
    }
    Uuid::new_v5(&NIGHTSCOUT_NAMESPACE, name.as_bytes())
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    const T: i64 = 1_768_464_000_000;

    #[test]
    fn namespace_is_nightscout_rocks() {
        assert_eq!(
            NIGHTSCOUT_NAMESPACE.to_string(),
            "4e696768-7473-636f-7574-526f636b7321"
        );
    }

    #[test]
    fn v3_identifier_entry_vector() {
        assert_eq!(
            v3_identifier(JsDevice::Text("synthetic-cgm"), EpochMillis::new(T), None).to_string(),
            "6b840500-97d0-5933-b68e-2d5eb0d244c3"
        );
    }

    #[test]
    fn v3_identifier_treatment_vector() {
        assert_eq!(
            v3_identifier(
                JsDevice::Text("synthetic-pump"),
                EpochMillis::new(T),
                Some("Meal Bolus")
            )
            .to_string(),
            "e674afa6-269e-50c3-ad8a-696143be12ed"
        );
    }

    #[test]
    fn v3_identifier_empty_event_type_is_ignored() {
        let date = EpochMillis::new(T);
        let device = JsDevice::Text("synthetic-cgm");
        assert_eq!(
            v3_identifier(device, date, Some("")),
            v3_identifier(JsDevice::Text("synthetic-cgm"), date, None)
        );
    }

    #[test]
    fn v3_identifier_missing_device_is_undefined() {
        assert_eq!(
            v3_identifier(JsDevice::Undefined, EpochMillis::new(T), None),
            Uuid::new_v5(&NIGHTSCOUT_NAMESPACE, b"undefined_1768464000000")
        );
    }

    #[test]
    fn v3_identifier_null_device_is_null() {
        assert_eq!(
            v3_identifier(JsDevice::Null, EpochMillis::new(T), None),
            Uuid::new_v5(&NIGHTSCOUT_NAMESPACE, b"null_1768464000000")
        );
    }

    #[test]
    fn sequence_object_ids_are_deterministic() {
        let source = NsIdSource::sequence(1_768_464_000, 1);
        assert_eq!(source.next_object_id().to_hex(), "69689e800000000000000001");
        assert_eq!(source.next_object_id().to_hex(), "69689e800000000000000002");
        let wrap = NsIdSource::sequence(1_768_464_000, 0x00ff_ffff);
        assert_eq!(wrap.next_object_id().to_hex(), "69689e800000000000ffffff");
        assert_eq!(wrap.next_object_id().to_hex(), "69689e800000000000000000");
    }

    #[test]
    fn system_object_id_is_lowercase_hex_and_parses_back() {
        let oid = NsIdSource::System.next_object_id();
        let hex = oid.to_hex();
        assert_eq!(hex.len(), 24);
        assert!(hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        assert_eq!(parse_object_id(&hex), Some(oid));
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after 1970")
            .as_secs();
        let ts = oid.timestamp().timestamp_millis() / 1000;
        let now = i64::try_from(now).expect("unix seconds fit i64");
        assert!(ts.abs_diff(now) <= 5, "timestamp {ts} vs now {now}");
    }

    #[test]
    fn object_id_parse_rejects_malformed() {
        assert_eq!(parse_object_id("69689e80000000000000001"), None);
        assert_eq!(parse_object_id("69689e8000000000000000010"), None);
        assert_eq!(parse_object_id("69689e80000000000000000g"), None);
        assert_eq!(parse_object_id(""), None);
    }

    #[test]
    fn object_id_parse_accepts_uppercase_hex() {
        let upper = parse_object_id("69689E800000000000000001");
        let lower = parse_object_id("69689e800000000000000001");
        assert!(upper.is_some());
        assert_eq!(upper, lower);
    }
}
