//! Shared document model for Nightscout collection storage (ADR 0006).
//!
//! Every collection table stores the raw JSON document (without `_id`) alongside an explicit
//! `(id, id_kind)` key and typed columns derived by Rust code. This module provides the shared
//! primitives used by every collection repository:
//!
//! - [`ObjectId`] and [`ObjectIdGen`]: Nightscout-compatible 12-byte ObjectIds.
//! - [`DocId`], [`IdKind`], and [`validate_identifier`]: the two stored `_id` forms (ObjectId vs
//!   verbatim string) and shared `_id`/`identifier` validation.
//! - [`Document`]: an order-preserving JSON object with whole-float normalisation, server-date
//!   stamping, and typed column accessors.
//! - [`SrvClock`]: a process-wide strictly monotonic millisecond clock for `srvModified`.
//! - [`json_path`]: validated SQLite JSON path builder for dynamic `find[...]` filters.

use std::borrow::Cow;
use std::fmt;
use std::sync::atomic::{AtomicI64, AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Number, Value};

/// Maximum length in bytes of a stored document `_id` or `identifier` (ADR 0006).
pub const MAX_ID_BYTES: usize = 256;

/// Mask for the 24-bit ObjectId counter.
const OBJECT_ID_COUNTER_MASK: u32 = 0x00ff_ffff;

/// Largest integer magnitude (`2^53`) where `f64` represents every integer exactly.
const MAX_SAFE_INT_F64: f64 = 9_007_199_254_740_992.0;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DocumentError {
    #[error("document must be a JSON object")]
    NotAnObject,
    #[error("document id must not be empty or blank")]
    EmptyId,
    #[error("document id exceeds the {MAX_ID_BYTES}-byte limit")]
    IdTooLong,
    #[error("invalid ObjectId hex string")]
    BadObjectId,
    #[error("invalid JSON field path")]
    BadFieldPath,
    #[error("OS randomness unavailable: {reason}")]
    Randomness { reason: String },
    #[error("failed to serialise document: {reason}")]
    Serialize { reason: String },
}

/// Current wall-clock time in epoch milliseconds. Pre-epoch clocks return `0`; overflow saturates
/// at `i64::MAX`.
fn now_ms() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(duration) => i64::try_from(duration.as_millis()).unwrap_or(i64::MAX),
        Err(_) => 0,
    }
}

/// Convert epoch milliseconds to ObjectId 32-bit epoch seconds, clamping negative values to `0`
/// and saturating values beyond `u32::MAX` seconds.
fn secs_from_ms(ms: i64) -> u32 {
    if ms <= 0 {
        0
    } else {
        u32::try_from(ms / 1_000).unwrap_or(u32::MAX)
    }
}

/// A 12-byte MongoDB / Nightscout ObjectId: 4-byte big-endian Unix seconds, 5 random process
/// bytes, and a 3-byte wrapping counter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectId([u8; 12]);

impl ObjectId {
    /// Parse exactly 24 ASCII hexadecimal characters (any case) into an [`ObjectId`].
    pub fn parse_hex(s: &str) -> Result<Self, DocumentError> {
        let bytes = s.as_bytes();
        if bytes.len() != 24 {
            return Err(DocumentError::BadObjectId);
        }
        let (pairs, _) = bytes.as_chunks::<2>();
        let mut out = [0u8; 12];
        for (slot, &[hi, lo]) in out.iter_mut().zip(pairs) {
            *slot = (hex_nibble(hi)? << 4) | hex_nibble(lo)?;
        }
        Ok(Self(out))
    }

    /// Unix timestamp in seconds embedded in the first 4 big-endian bytes.
    pub fn timestamp(&self) -> u32 {
        let [t0, t1, t2, t3, ..] = self.0;
        u32::from_be_bytes([t0, t1, t2, t3])
    }

    /// Raw 12-byte representation.
    pub fn as_bytes(&self) -> &[u8; 12] {
        &self.0
    }
}

impl fmt::Display for ObjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

fn hex_nibble(b: u8) -> Result<u8, DocumentError> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(DocumentError::BadObjectId),
    }
}

/// Process-wide generator for [`ObjectId`] values.
#[derive(Debug)]
pub struct ObjectIdGen {
    process: [u8; 5],
    counter: AtomicU32,
}

impl ObjectIdGen {
    /// Seed the 5 process bytes and 24-bit initial counter from the OS CSPRNG.
    pub fn new() -> Result<Self, DocumentError> {
        let mut seed = [0u8; 8];
        getrandom::fill(&mut seed).map_err(|e| DocumentError::Randomness {
            reason: e.to_string(),
        })?;
        let [p0, p1, p2, p3, p4, c0, c1, c2] = seed;
        let process = [p0, p1, p2, p3, p4];
        let counter = u32::from_be_bytes([0, c0, c1, c2]);
        Ok(Self::with(process, counter))
    }

    /// Construct a deterministic generator with explicit process bytes and starting counter.
    pub fn with(process: [u8; 5], counter: u32) -> Self {
        Self {
            process,
            counter: AtomicU32::new(counter & OBJECT_ID_COUNTER_MASK),
        }
    }

    /// Generate an [`ObjectId`] stamped with `secs` Unix seconds.
    pub fn generate_at(&self, secs: u32) -> ObjectId {
        let count = self.counter.fetch_add(1, Ordering::Relaxed) & OBJECT_ID_COUNTER_MASK;
        let [t0, t1, t2, t3] = secs.to_be_bytes();
        let [p0, p1, p2, p3, p4] = self.process;
        let [_, c0, c1, c2] = count.to_be_bytes();
        ObjectId([t0, t1, t2, t3, p0, p1, p2, p3, p4, c0, c1, c2])
    }

    /// Generate an [`ObjectId`] using the current wall-clock time (saturating at `u32::MAX`
    /// seconds and clamping pre-epoch times to `0`).
    pub fn generate(&self) -> ObjectId {
        self.generate_at(secs_from_ms(now_ms()))
    }
}

/// Discriminator stored in the `id_kind` column of every collection table (ADR 0006).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i64)]
pub enum IdKind {
    ObjectId = 0,
    String = 1,
}

impl IdKind {
    pub const fn as_i64(self) -> i64 {
        self as i64
    }
}

/// Validate a document `identifier` (or string `_id`). Rejects empty/blank strings with
/// [`DocumentError::EmptyId`] and strings longer than [`MAX_ID_BYTES`] bytes with
/// [`DocumentError::IdTooLong`].
pub fn validate_identifier(s: &str) -> Result<&str, DocumentError> {
    if s.len() > MAX_ID_BYTES {
        return Err(DocumentError::IdTooLong);
    }
    if s.trim().is_empty() {
        return Err(DocumentError::EmptyId);
    }
    Ok(s)
}

/// A document `_id` in one of the two forms t1scout stores: a 12-byte [`ObjectId`] or a
/// verbatim non-blank string up to [`MAX_ID_BYTES`] bytes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DocId {
    ObjectId(ObjectId),
    Str(String),
}

impl DocId {
    /// Parse a 24-hex string (any case) as an [`ObjectId`] form [`DocId`].
    pub fn object_id_from_hex(s: &str) -> Result<Self, DocumentError> {
        ObjectId::parse_hex(s).map(Self::ObjectId)
    }

    /// Validate and wrap a verbatim string `_id`. Rejects empty/blank strings and strings longer
    /// than [`MAX_ID_BYTES`] bytes.
    pub fn string(s: impl Into<String>) -> Result<Self, DocumentError> {
        let s = s.into();
        validate_identifier(&s)?;
        Ok(Self::Str(s))
    }

    /// Parse MongoDB Extended JSON `{"$oid": "<24 hex>"}` into an [`ObjectId`] form [`DocId`].
    pub fn from_extended_json(value: &Value) -> Result<Self, DocumentError> {
        let Value::Object(map) = value else {
            return Err(DocumentError::BadObjectId);
        };
        if map.len() != 1 {
            return Err(DocumentError::BadObjectId);
        }
        let Some(Value::String(hex)) = map.get("$oid") else {
            return Err(DocumentError::BadObjectId);
        };
        Self::object_id_from_hex(hex)
    }

    /// Return the `(id, id_kind)` pair stored in SQLite. ObjectIds are lower-case 24-char hex;
    /// string ids are stored verbatim.
    pub fn stored(&self) -> (Cow<'_, str>, IdKind) {
        match self {
            Self::ObjectId(oid) => (Cow::Owned(oid.to_string()), IdKind::ObjectId),
            Self::Str(s) => (Cow::Borrowed(s.as_str()), IdKind::String),
        }
    }
}

impl fmt::Display for DocId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ObjectId(oid) => write!(f, "{oid}"),
            Self::Str(s) => f.write_str(s),
        }
    }
}

/// An order-preserving JSON object representing a stored Nightscout document (ADR 0006).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document(Map<String, Value>);

impl Document {
    /// Validate that `value` is a JSON object and recursively normalise whole-number floats within
    /// `±2^53` to integers (matching Node/V8 JSON output).
    pub fn from_json(value: Value) -> Result<Self, DocumentError> {
        let Value::Object(mut map) = value else {
            return Err(DocumentError::NotAnObject);
        };
        for v in map.values_mut() {
            normalise_value(v);
        }
        Ok(Self(map))
    }

    /// Remove and return `_id`, preserving the order of all remaining keys.
    pub fn take_id(&mut self) -> Option<Value> {
        self.0.shift_remove("_id")
    }

    /// Stamp `srvModified` and, when `Some`, `srvCreated`. Existing keys are overwritten in place
    /// (preserving key order); missing keys are appended. Passing `None` for `srv_created` leaves
    /// `srvCreated` untouched (absent stays absent).
    pub fn set_server_dates(&mut self, srv_modified: i64, srv_created: Option<i64>) {
        set_field(&mut self.0, "srvModified", Value::from(srv_modified));
        if let Some(created) = srv_created {
            set_field(&mut self.0, "srvCreated", Value::from(created));
        }
    }

    /// Read a top-level integer field for a typed column. Returns `Some` only when the value is an
    /// `i64` integer (or a whole-number float within `±2^53`), and `None` for strings, non-whole
    /// floats, booleans, null, or out-of-range numbers.
    pub fn typed_i64(&self, key: &str) -> Option<i64> {
        match self.0.get(key) {
            Some(Value::Number(n)) => {
                if let Some(i) = n.as_i64() {
                    Some(i)
                } else if let Some(f) = n.as_f64() {
                    whole_f64_to_i64(f)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// Derive the `srv_modified` column value. An integer is returned as-is; a finite non-whole
    /// float is rounded **up** (`ceil`) so strict `srv_modified > cursor` with an integer cursor
    /// is exact for v3 history (`x > c ⇔ ceil(x) > c`, v3-history-002/011). Non-numbers and
    /// out-of-range numbers return `None`.
    pub fn srv_modified_col(&self) -> Option<i64> {
        match self.0.get("srvModified") {
            Some(Value::Number(n)) => {
                if let Some(i) = n.as_i64() {
                    Some(i)
                } else if let Some(f) = n.as_f64() {
                    ceil_f64_to_i64(f)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// Read a top-level string field for a typed column. Returns `Some` only for JSON strings.
    pub fn typed_str(&self, key: &str) -> Option<&str> {
        self.0.get(key).and_then(Value::as_str)
    }

    /// Derive the `is_valid` column value. Returns `false` **only** when `isValid` is JSON `false`
    /// (v1-query-090); absent, `true`, `"false"`, `0`, and `null` are all valid (`true`).
    pub fn is_valid(&self) -> bool {
        !matches!(self.0.get("isValid"), Some(Value::Bool(false)))
    }

    /// Serialise the document for the `doc` TEXT column.
    pub fn to_stored_json(&self) -> Result<String, DocumentError> {
        serde_json::to_string(&self.0).map_err(|e| DocumentError::Serialize {
            reason: e.to_string(),
        })
    }

    /// Look up a top-level field.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.0.get(key)
    }

    /// Borrow the underlying order-preserving JSON map.
    pub fn as_map(&self) -> &Map<String, Value> {
        &self.0
    }

    /// Consume the document and return its underlying JSON map.
    pub fn into_map(self) -> Map<String, Value> {
        self.0
    }
}

fn set_field(map: &mut Map<String, Value>, key: &str, value: Value) {
    if let Some(slot) = map.get_mut(key) {
        *slot = value;
    } else {
        map.insert(key.to_owned(), value);
    }
}

fn normalise_value(value: &mut Value) {
    match value {
        Value::Number(n) => {
            if !n.is_i64()
                && !n.is_u64()
                && let Some(f) = n.as_f64()
                && let Some(i) = whole_f64_to_i64(f)
            {
                *n = Number::from(i);
            }
        }
        Value::Array(items) => {
            for item in items {
                normalise_value(item);
            }
        }
        Value::Object(map) => {
            for v in map.values_mut() {
                normalise_value(v);
            }
        }
        Value::Null | Value::Bool(_) | Value::String(_) => {}
    }
}

fn whole_f64_to_i64(f: f64) -> Option<i64> {
    if f.is_finite() && f.fract() == 0.0 && (-MAX_SAFE_INT_F64..=MAX_SAFE_INT_F64).contains(&f) {
        #[allow(
            clippy::cast_possible_truncation,
            reason = "f is finite, whole, and within ±2^53, which fits losslessly in i64"
        )]
        Some(f as i64)
    } else {
        None
    }
}

fn ceil_f64_to_i64(f: f64) -> Option<i64> {
    if !f.is_finite() {
        return None;
    }
    let ceiled = f.ceil();
    // `i64::MIN as f64` is exact (-2^63); `i64::MAX as f64` rounds up to 2^63, so require strictly less.
    const MIN_I64_F64: f64 = -9_223_372_036_854_775_808.0;
    const MAX_I64_EXCLUSIVE_F64: f64 = 9_223_372_036_854_775_808.0;
    if (MIN_I64_F64..MAX_I64_EXCLUSIVE_F64).contains(&ceiled) {
        #[allow(
            clippy::cast_possible_truncation,
            reason = "ceiled is finite, integral, and in [-2^63, 2^63), which fits in i64"
        )]
        Some(ceiled as i64)
    } else {
        None
    }
}

/// Process-wide strictly monotonic millisecond clock for `srvModified` (v3-common-053).
///
/// Seeded at startup from `MAX(srv_modified)` across all collections so writes always sort after
/// previously stored or imported documents (mig-doc-007).
#[derive(Debug)]
pub struct SrvClock {
    last: AtomicI64,
}

impl SrvClock {
    /// Create a clock seeded with `floor`. The next timestamp returned will be strictly greater
    /// than `floor`.
    pub fn new(floor: i64) -> Self {
        Self {
            last: AtomicI64::new(floor),
        }
    }

    /// Raise the floor to at least `ms`; never lowers it.
    pub fn advance_to(&self, ms: i64) {
        self.last.fetch_max(ms, Ordering::AcqRel);
    }

    /// Return `max(now_ms, last + 1)` atomically, never repeating or moving backwards.
    pub fn next_at(&self, now_ms: i64) -> i64 {
        let mut prev = self.last.load(Ordering::Acquire);
        loop {
            let next = now_ms.max(prev.saturating_add(1));
            match self
                .last
                .compare_exchange_weak(prev, next, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => return next,
                Err(observed) => prev = observed,
            }
        }
    }

    /// Return the next monotonic timestamp using the current wall-clock time.
    pub fn next(&self) -> i64 {
        self.next_at(now_ms())
    }
}

/// Validate a dotted field name and build a quoted SQLite JSON path (`$."seg"`).
///
/// The returned path is meant to be **bound as a SQL parameter** to `json_extract` / `json_type`,
/// never interpolated into SQL. Rejects empty paths, empty segments, `"`, `\`, and control
/// characters with [`DocumentError::BadFieldPath`].
pub fn json_path(field: &str) -> Result<String, DocumentError> {
    if field.is_empty() {
        return Err(DocumentError::BadFieldPath);
    }
    let mut out = String::with_capacity(field.len() + 4);
    out.push('$');
    for segment in field.split('.') {
        if segment.is_empty()
            || segment
                .chars()
                .any(|c| c == '"' || c == '\\' || c.is_control())
        {
            return Err(DocumentError::BadFieldPath);
        }
        out.push_str(".\"");
        out.push_str(segment);
        out.push('"');
    }
    Ok(out)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit tests may unwrap/expect on invariant assertions"
)]
mod tests {
    use std::collections::HashSet;
    use std::sync::Arc;
    use std::thread;

    use proptest::prelude::*;
    use serde_json::json;

    use super::*;

    fn arb_key() -> impl Strategy<Value = String> {
        prop_oneof![Just(String::new()), "[a-zA-Z0-9_.-]{1,12}", "\\PC{0,12}",]
    }

    fn arb_number() -> impl Strategy<Value = Value> {
        prop_oneof![
            Just(Value::from(i64::MIN)),
            Just(Value::from(i64::MAX)),
            Just(Value::from(u64::MAX)),
            Just(Value::from(0i64)),
            Just(json!(-0.0)),
            any::<i64>().prop_map(Value::from),
            any::<u64>().prop_map(Value::from),
            any::<f64>()
                .prop_filter_map("finite f64", |f| { Number::from_f64(f).map(Value::Number) }),
        ]
    }

    fn arb_json_value() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::Bool),
            arb_number(),
            "\\PC{0,24}".prop_map(Value::String),
        ];
        leaf.prop_recursive(4, 32, 6, |inner| {
            prop_oneof![
                prop::collection::vec(inner.clone(), 0..6).prop_map(Value::Array),
                prop::collection::vec((arb_key(), inner), 0..6).prop_map(|entries| {
                    let mut map = Map::new();
                    for (k, v) in entries {
                        map.insert(k, v);
                    }
                    Value::Object(map)
                }),
            ]
        })
    }

    fn arb_json_object() -> impl Strategy<Value = Value> {
        prop::collection::vec((arb_key(), arb_json_value()), 0..10).prop_map(|entries| {
            let mut map = Map::new();
            for (k, v) in entries {
                map.insert(k, v);
            }
            Value::Object(map)
        })
    }

    fn assert_same_value_and_key_order(a: &Value, b: &Value) {
        assert_eq!(a, b);
        match (a, b) {
            (Value::Object(ma), Value::Object(mb)) => {
                let keys_a: Vec<&String> = ma.keys().collect();
                let keys_b: Vec<&String> = mb.keys().collect();
                assert_eq!(keys_a, keys_b);
                for (va, vb) in ma.values().zip(mb.values()) {
                    assert_same_value_and_key_order(va, vb);
                }
            }
            (Value::Array(aa), Value::Array(ab)) => {
                assert_eq!(aa.len(), ab.len());
                for (va, vb) in aa.iter().zip(ab.iter()) {
                    assert_same_value_and_key_order(va, vb);
                }
            }
            _ => {}
        }
    }

    fn expected_normalised(value: &Value) -> Value {
        match value {
            Value::Number(n) => {
                if !n.is_i64()
                    && !n.is_u64()
                    && let Some(f) = n.as_f64()
                    && f.is_finite()
                    && f.fract() == 0.0
                    && (-MAX_SAFE_INT_F64..=MAX_SAFE_INT_F64).contains(&f)
                {
                    #[allow(
                        clippy::cast_possible_truncation,
                        reason = "f is finite, whole, and within ±2^53, which fits losslessly in i64"
                    )]
                    Value::from(f as i64)
                } else {
                    Value::Number(n.clone())
                }
            }
            Value::Array(items) => Value::Array(items.iter().map(expected_normalised).collect()),
            Value::Object(map) => {
                let mut out = Map::with_capacity(map.len());
                for (k, v) in map {
                    out.insert(k.clone(), expected_normalised(v));
                }
                Value::Object(out)
            }
            Value::Null | Value::Bool(_) | Value::String(_) => value.clone(),
        }
    }

    proptest! {
        #[test]
        fn round_trip_preserves_values_and_key_order(obj in arb_json_object()) {
            let expected = expected_normalised(&obj);
            let doc = Document::from_json(obj).expect("object should parse");
            assert_same_value_and_key_order(&expected, &Value::Object(doc.as_map().clone()));
            let stored = doc.to_stored_json().expect("serialisation should succeed");
            let parsed: Value = serde_json::from_str(&stored).expect("stored JSON should parse");
            assert_same_value_and_key_order(&expected, &parsed);
        }

        #[test]
        fn take_id_and_set_server_dates_preserve_other_key_order(
            entries in prop::collection::vec((arb_key(), arb_json_value()), 0..10),
            has_id in any::<bool>(),
            has_srv_mod in any::<bool>(),
            has_srv_created in any::<bool>(),
            srv_mod in any::<i64>(),
            srv_created in prop::option::of(any::<i64>()),
        ) {
            let mut map = Map::new();
            for (k, v) in entries {
                if k != "_id" && k != "srvModified" && k != "srvCreated" {
                    map.insert(k, v);
                }
            }
            if has_id {
                map.insert("_id".to_owned(), json!("some-id"));
            }
            if has_srv_mod {
                map.insert("srvModified".to_owned(), json!(1));
            }
            if has_srv_created {
                map.insert("srvCreated".to_owned(), json!(1));
            }

            let mut doc = Document::from_json(Value::Object(map)).unwrap();
            let other_keys_before: Vec<String> = doc
                .as_map()
                .keys()
                .filter(|k| k.as_str() != "_id" && k.as_str() != "srvModified" && k.as_str() != "srvCreated")
                .cloned()
                .collect();
            let srv_mod_pos_before = doc.as_map().keys().position(|k| k == "srvModified");

            let taken = doc.take_id();
            assert_eq!(taken.is_some(), has_id);
            assert!(doc.get("_id").is_none());

            doc.set_server_dates(srv_mod, srv_created);

            let other_keys_after: Vec<String> = doc
                .as_map()
                .keys()
                .filter(|k| k.as_str() != "_id" && k.as_str() != "srvModified" && k.as_str() != "srvCreated")
                .cloned()
                .collect();
            assert_eq!(other_keys_before, other_keys_after);

            let srv_mod_pos_after = doc.as_map().keys().position(|k| k == "srvModified");
            if let Some(before_idx) = srv_mod_pos_before {
                let expected_idx = if has_id { before_idx - 1 } else { before_idx };
                assert_eq!(srv_mod_pos_after, Some(expected_idx));
            } else {
                // Newly inserted `srvModified` is appended before an appended `srvCreated` (if any).
                let expected_idx = if srv_created.is_some() && !has_srv_created {
                    doc.as_map().len() - 2
                } else {
                    doc.as_map().len() - 1
                };
                assert_eq!(srv_mod_pos_after, Some(expected_idx));
            }
        }
    }

    #[test]
    fn number_normalisation_rules() {
        let big_safe_plus_two: f64 = 9_007_199_254_740_994.0; // 2^53 + 2
        let val = json!({
            "whole": 120.0,
            "date": 1_768_464_000_000.0,
            "frac": 1.5,
            "big_frac": 1.5e12 + 0.5,
            "beyond_safe": big_safe_plus_two,
            "u64_max": u64::MAX,
            "neg_zero": -0.0,
        });
        let doc = Document::from_json(val).unwrap();

        assert_eq!(doc.get("whole").and_then(Value::as_i64), Some(120));
        assert!(doc.get("whole").unwrap().is_i64());

        assert_eq!(doc.typed_i64("date"), Some(1_768_464_000_000));
        assert!(doc.get("date").unwrap().is_i64());

        assert_eq!(doc.get("frac").and_then(Value::as_f64), Some(1.5));
        assert!(doc.get("frac").unwrap().is_f64());

        assert_eq!(
            doc.get("big_frac").and_then(Value::as_f64),
            Some(1.5e12 + 0.5)
        );
        assert!(doc.get("big_frac").unwrap().is_f64());

        assert_eq!(
            doc.get("beyond_safe").and_then(Value::as_f64),
            Some(big_safe_plus_two)
        );
        assert!(doc.get("beyond_safe").unwrap().is_f64());

        assert_eq!(doc.get("u64_max").and_then(Value::as_u64), Some(u64::MAX));
        let stored = doc.to_stored_json().unwrap();
        let reparsed: Value = serde_json::from_str(&stored).unwrap();
        assert_eq!(
            reparsed.get("u64_max").and_then(Value::as_u64),
            Some(u64::MAX)
        );

        assert_eq!(doc.get("neg_zero").and_then(Value::as_i64), Some(0));
        assert!(doc.get("neg_zero").unwrap().is_i64());
    }

    #[test]
    fn from_json_rejects_non_objects() {
        for bad in [json!([]), json!("hello"), json!(42), json!(null)] {
            assert_eq!(Document::from_json(bad), Err(DocumentError::NotAnObject));
        }
    }

    #[test]
    fn server_dates_insert_replace_and_patch() {
        // Insert overwrites client-sent values and sets both.
        let mut insert_doc = Document::from_json(json!({
            "type": "sgv",
            "srvModified": 100,
            "srvCreated": 50
        }))
        .unwrap();
        insert_doc.set_server_dates(1_000, Some(1_000));
        assert_eq!(insert_doc.typed_i64("srvModified"), Some(1_000));
        assert_eq!(insert_doc.typed_i64("srvCreated"), Some(1_000));

        // Replace keeps an existing stored srvCreated.
        let mut replace_doc = Document::from_json(json!({"type": "sgv"})).unwrap();
        replace_doc.set_server_dates(2_000, Some(1_000));
        assert_eq!(replace_doc.typed_i64("srvModified"), Some(2_000));
        assert_eq!(replace_doc.typed_i64("srvCreated"), Some(1_000));

        // PATCH / None leaves an absent srvCreated absent.
        let mut patch_doc = Document::from_json(json!({"type": "sgv"})).unwrap();
        patch_doc.set_server_dates(3_000, None);
        assert_eq!(patch_doc.typed_i64("srvModified"), Some(3_000));
        assert!(patch_doc.get("srvCreated").is_none());

        // Replace of a stored document without srvCreated passes Some(srv_modified) (v3-common-053).
        let mut replace_no_created = Document::from_json(json!({"type": "sgv"})).unwrap();
        replace_no_created.set_server_dates(4_000, Some(4_000));
        assert_eq!(replace_no_created.typed_i64("srvModified"), Some(4_000));
        assert_eq!(replace_no_created.typed_i64("srvCreated"), Some(4_000));
    }

    #[test]
    fn typed_accessors_and_is_valid() {
        let doc = Document::from_json(json!({
            "date": 1_768_464_000_000i64,
            "created_at": "2026-01-15T08:00:00.000Z",
            "srvModified": 1_768_464_000_123.9
        }))
        .unwrap();
        assert_eq!(doc.typed_i64("date"), Some(1_768_464_000_000));
        assert_eq!(
            doc.typed_str("created_at"),
            Some("2026-01-15T08:00:00.000Z")
        );
        // Non-whole float srvModified rounds UP (ceil) so strict `srv_modified > cursor` with an
        // integer cursor is exact (x > c <=> ceil(x) > c, v3-history-002/011).
        assert_eq!(doc.srv_modified_col(), Some(1_768_464_000_124));

        // For cursor 1000 and srvModified 1000.5, MongoDB matches (1000.5 > 1000); ceil(1000.5) =
        // 1001 > 1000 keeps it visible, whereas floor(1000.5) = 1000 would hide it.
        let frac_after_cursor = Document::from_json(json!({"srvModified": 1000.5})).unwrap();
        assert_eq!(frac_after_cursor.srv_modified_col(), Some(1001));
        assert!(frac_after_cursor.srv_modified_col().unwrap() > 1000);

        let wrong_types = Document::from_json(json!({
            "date": "2026-01-15T08:00:00.000Z",
            "created_at": 1_768_464_000_000i64,
            "srvModified": "not-a-number"
        }))
        .unwrap();
        assert_eq!(wrong_types.typed_i64("date"), None);
        assert_eq!(wrong_types.typed_str("created_at"), None);
        assert_eq!(wrong_types.srv_modified_col(), None);

        // Negative non-whole float also rounds UP (ceil).
        let neg_float = Document::from_json(json!({"srvModified": -1.2})).unwrap();
        assert_eq!(neg_float.srv_modified_col(), Some(-1));

        // is_valid is false ONLY for JSON false (v1-query-090).
        assert!(Document::from_json(json!({})).unwrap().is_valid());
        assert!(
            Document::from_json(json!({"isValid": true}))
                .unwrap()
                .is_valid()
        );
        assert!(
            !Document::from_json(json!({"isValid": false}))
                .unwrap()
                .is_valid()
        );
        assert!(
            Document::from_json(json!({"isValid": "false"}))
                .unwrap()
                .is_valid()
        );
        assert!(
            Document::from_json(json!({"isValid": 0}))
                .unwrap()
                .is_valid()
        );
        assert!(
            Document::from_json(json!({"isValid": null}))
                .unwrap()
                .is_valid()
        );
    }

    #[test]
    fn object_id_generation_wrap_and_bounds() {
        let process = [0xaa, 0xbb, 0xcc, 0xdd, 0xee];
        let id_gen = ObjectIdGen::with(process, 0x00ff_fffe);

        let id1 = id_gen.generate_at(0x6500_0001);
        let id2 = id_gen.generate_at(0x6500_0001);
        let id3 = id_gen.generate_at(0x6500_0002);

        let s1 = id1.to_string();
        assert_eq!(s1.len(), 24);
        assert!(
            s1.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        );
        assert_eq!(s1, "65000001aabbccddeefffffe");
        assert_eq!(id1.timestamp(), 0x6500_0001);
        assert_eq!(id2.to_string(), "65000001aabbccddeeffffff");
        // Counter wraps at 2^24 to 000000; process bytes stay constant.
        assert_eq!(id3.to_string(), "65000002aabbccddee000000");
        assert_eq!(id3.timestamp(), 0x6500_0002);
        assert_eq!(id1.as_bytes().get(4..9), Some(process.as_slice()));
        assert_eq!(id2.as_bytes().get(4..9), Some(process.as_slice()));
        assert_eq!(id3.as_bytes().get(4..9), Some(process.as_slice()));

        // Out-of-range seconds: pre-epoch clamps to 0, overflow saturates to u32::MAX.
        assert_eq!(secs_from_ms(-5_000), 0);
        assert_eq!(secs_from_ms(0), 0);
        assert_eq!(secs_from_ms(1_768_464_000_000), 1_768_464_000);
        assert_eq!(secs_from_ms(i64::from(u32::MAX) * 1_000), u32::MAX);
        assert_eq!(secs_from_ms(i64::from(u32::MAX) * 1_000 + 1_000), u32::MAX);
        assert_eq!(secs_from_ms(i64::MAX), u32::MAX);

        // OS-seeded generator works.
        let os_gen = ObjectIdGen::new().expect("OS randomness should succeed");
        let generated = os_gen.generate();
        assert_eq!(generated.to_string().len(), 24);
    }

    #[test]
    fn object_id_parse_hex() {
        let lower = ObjectId::parse_hex("507f1f77bcf86cd799439011").unwrap();
        let upper = ObjectId::parse_hex("507F1F77BCF86CD799439011").unwrap();
        let mixed = ObjectId::parse_hex("507f1F77bCf86cD799439011").unwrap();
        assert_eq!(lower, upper);
        assert_eq!(lower, mixed);
        assert_eq!(upper.to_string(), "507f1f77bcf86cd799439011");

        for bad in [
            "",
            "507f1f77bcf86cd79943901",   // 23 chars
            "507f1f77bcf86cd7994390111", // 25 chars
            "507f1f77bcf86cd79943901g",  // non-hex
            "507f1f77bcf86cd79943901 ",  // space
        ] {
            assert_eq!(ObjectId::parse_hex(bad), Err(DocumentError::BadObjectId));
        }
    }

    #[test]
    fn doc_id_forms_and_validation() {
        // Extended JSON {"$oid": "<hex>"} -> ObjectId (v1-entries-054).
        let oid = DocId::from_extended_json(&json!({"$oid": "507F1F77BCF86CD799439011"})).unwrap();
        assert_eq!(
            oid.stored(),
            (Cow::Borrowed("507f1f77bcf86cd799439011"), IdKind::ObjectId)
        );

        // Bad extended JSON forms rejected.
        for bad in [
            json!({"$oid": "not-hex"}),
            json!({"$oid": "507f1f77bcf86cd799439011", "extra": 1}),
            json!(null),
            json!(""),
            json!(12345),
            json!({}),
            json!({"other": "507f1f77bcf86cd799439011"}),
        ] {
            assert_eq!(
                DocId::from_extended_json(&bad),
                Err(DocumentError::BadObjectId)
            );
        }

        // ObjectId and the same 24-hex text as a string are distinct (v3-doc-011, mig-id-001).
        let hex = "507f1f77bcf86cd799439011";
        let as_oid = DocId::object_id_from_hex(hex).unwrap();
        let as_str = DocId::string(hex).unwrap();
        assert_ne!(as_oid, as_str);
        assert_eq!(as_oid.stored(), (Cow::Borrowed(hex), IdKind::ObjectId));
        assert_eq!(as_str.stored(), (Cow::Borrowed(hex), IdKind::String));

        // String form keeps case and UUIDs verbatim (v1-query-070, v3-common-051).
        let upper_hex = DocId::string("507F1F77BCF86CD799439011").unwrap();
        assert_eq!(
            upper_hex.stored(),
            (Cow::Borrowed("507F1F77BCF86CD799439011"), IdKind::String)
        );
        let uuid = "6b840500-97d0-5933-b68e-2d5eb0d244c3";
        assert_eq!(
            DocId::string(uuid).unwrap().stored(),
            (Cow::Borrowed(uuid), IdKind::String)
        );

        // Empty/blank rejected with EmptyId; > 256 bytes rejected with IdTooLong.
        assert_eq!(DocId::string(""), Err(DocumentError::EmptyId));
        assert_eq!(DocId::string("   \t\n "), Err(DocumentError::EmptyId));
        let max_ok = "a".repeat(MAX_ID_BYTES);
        assert!(DocId::string(max_ok).is_ok());
        let too_long = "a".repeat(MAX_ID_BYTES + 1);
        assert_eq!(DocId::string(too_long), Err(DocumentError::IdTooLong));
    }

    #[test]
    fn validate_identifier_checks_blank_and_length() {
        assert_eq!(validate_identifier(""), Err(DocumentError::EmptyId));
        assert_eq!(validate_identifier("   \t\n "), Err(DocumentError::EmptyId));
        assert_eq!(validate_identifier("valid-id"), Ok("valid-id"));
        let max_ok = "a".repeat(MAX_ID_BYTES);
        assert_eq!(validate_identifier(&max_ok), Ok(max_ok.as_str()));
        let too_long = "a".repeat(MAX_ID_BYTES + 1);
        assert_eq!(
            validate_identifier(&too_long),
            Err(DocumentError::IdTooLong)
        );
    }

    #[test]
    fn srv_clock_monotonic_floor_and_concurrency() {
        // Seeded floor (mig-doc-007).
        let clock = SrvClock::new(10_000);
        let mut prev = clock.next_at(5_000);
        assert_eq!(prev, 10_001);

        // Forward, standing still, and backwards wall-clock times never repeat or decrease.
        for now in [
            10_001, 10_000, 9_000, 10_005, 10_005, 10_005, 10_002, 20_000,
        ] {
            let next = clock.next_at(now);
            assert!(next > prev, "expected {next} > {prev}");
            prev = next;
        }

        // advance_to raises the floor and never lowers it.
        clock.advance_to(1_000);
        let after_low = clock.next_at(1_000);
        assert_eq!(after_low, prev + 1);

        clock.advance_to(50_000);
        let after_high = clock.next_at(1_000);
        assert_eq!(after_high, 50_001);

        // 8 threads x 10k next() -> 80k distinct values.
        let shared = Arc::new(SrvClock::new(0));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let c = Arc::clone(&shared);
                thread::spawn(move || (0..10_000).map(|_| c.next()).collect::<Vec<i64>>())
            })
            .collect();

        let mut all = HashSet::with_capacity(80_000);
        for handle in handles {
            let vals = handle.join().expect("thread should not panic");
            for v in vals {
                assert!(all.insert(v), "duplicate srvModified {v}");
            }
        }
        assert_eq!(all.len(), 80_000);
    }

    #[test]
    fn json_path_validation() {
        assert_eq!(json_path("sgv").unwrap(), "$.\"sgv\"");
        assert_eq!(
            json_path("uploader.battery").unwrap(),
            "$.\"uploader\".\"battery\""
        );

        for bad in [
            "", ".", ".sgv", "sgv.", "a..b", "a\"b", "a\\b", "a\0b", "a\nb", "a\x1fb", "a\x7fb",
        ] {
            assert_eq!(
                json_path(bad),
                Err(DocumentError::BadFieldPath),
                "expected BadFieldPath for {bad:?}"
            );
        }
    }
}
