//! The KD-42 full-document copy stored on `ns_devicestatus.original`.
//!
//! `Extra` cannot hold this: it returns `None` for an empty map, uses per-level 128 KiB limits, and names
//! errors "unknown fields …". `original` is NOT NULL, must accept `{}`, and uses 512 KiB / 256 keys.

use serde_json::{Map, Value};

use crate::pipeline::extra::has_object_over;

/// ADR 0006 §7 `extra` per document, reused as the `original` cap (KD-45).
pub(crate) const ORIGINAL_MAX_BYTES: usize = 512 * 1024;
/// ADR 0006 §7 keys per object, at any depth.
pub(crate) const ORIGINAL_MAX_KEYS: usize = 256;

/// Checked compact JSON text of one device-status document. The only value bound to `jsonb(?)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Original(String);

impl Original {
    /// Always produces text, including `{}`. Over a cap → [`OriginalError`].
    pub(crate) fn check(map: Map<String, Value>) -> Result<Self, OriginalError> {
        if has_object_over(&map, ORIGINAL_MAX_KEYS) {
            return Err(OriginalError::TooManyKeys {
                max: ORIGINAL_MAX_KEYS,
            });
        }
        let text = Value::Object(map).to_string();
        if text.len() > ORIGINAL_MAX_BYTES {
            return Err(OriginalError::TooLarge {
                max: ORIGINAL_MAX_BYTES,
            });
        }
        Ok(Self(text))
    }

    pub(crate) fn as_text(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum OriginalError {
    #[error("document exceeds {max} bytes")]
    TooLarge { max: usize },
    #[error("document exceeds {max} keys in one object")]
    TooManyKeys { max: usize },
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn map(value: Value) -> Map<String, Value> {
        match value {
            Value::Object(map) => map,
            other => panic!("not an object: {other}"),
        }
    }

    fn sized(bytes: usize) -> Map<String, Value> {
        let overhead = r#"{"k":""}"#.len();
        map(json!({ "k": "x".repeat(bytes - overhead) }))
    }

    fn keys(n: usize) -> Map<String, Value> {
        (0..n).map(|i| (format!("k{i}"), json!(0))).collect()
    }

    #[test]
    fn empty_map_is_empty_object_text() {
        let original = Original::check(Map::new()).expect("empty");
        assert_eq!(original.as_text(), "{}");
    }

    #[test]
    fn size_cap_is_exact() {
        let original = Original::check(sized(ORIGINAL_MAX_BYTES)).expect("exactly the cap");
        assert_eq!(original.as_text().len(), ORIGINAL_MAX_BYTES);
        assert_eq!(
            Original::check(sized(ORIGINAL_MAX_BYTES + 1)),
            Err(OriginalError::TooLarge {
                max: ORIGINAL_MAX_BYTES
            })
        );
    }

    #[test]
    fn key_count_is_exact() {
        assert!(Original::check(keys(ORIGINAL_MAX_KEYS)).is_ok());
        assert_eq!(
            Original::check(keys(ORIGINAL_MAX_KEYS + 1)),
            Err(OriginalError::TooManyKeys {
                max: ORIGINAL_MAX_KEYS
            })
        );
    }
}
