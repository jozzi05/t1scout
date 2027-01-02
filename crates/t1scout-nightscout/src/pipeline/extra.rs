//! `extra` caps (ADR 0006 §7): the unknown fields of each modelled level, serialised once, bounded per level, per
//! document and in keys per object.

use serde_json::{Map, Value};

use super::error::cap_text;

/// Bounds for the `extra` text of one document.
pub(crate) struct ExtraLimits {
    /// Bytes of one level's compact JSON text.
    pub(crate) level_bytes: usize,
    /// Bytes of all levels of one document together.
    pub(crate) document_bytes: usize,
    /// Keys of any object inside a level, the level's own map included.
    pub(crate) keys_per_object: usize,
}

/// ADR 0006 §7, every collection but `settings`.
pub(crate) const EXTRA_LIMITS: ExtraLimits = ExtraLimits {
    level_bytes: 128 * 1024,
    document_bytes: 512 * 1024,
    keys_per_object: 256,
};

/// ADR 0006 §7, `settings` (app settings live almost entirely in `extra`).
pub(crate) const SETTINGS_EXTRA_LIMITS: ExtraLimits = ExtraLimits {
    level_bytes: 1024 * 1024,
    document_bytes: 1024 * 1024,
    keys_per_object: 4_096,
};

/// Bytes used so far by one document's levels.
pub(crate) struct ExtraBudget {
    limits: &'static ExtraLimits,
    used: usize,
}

impl ExtraBudget {
    pub(crate) fn new(limits: &'static ExtraLimits) -> Self {
        Self { limits, used: 0 }
    }
}

/// Top-level keys Nightscout reads as a body credential (auth-secret-007, auth-v1-002). t1scout never stores them
/// in a record (KD-97): [`Extra::check`] and the device-status `Original::check` drop them, renderers skip them.
const CREDENTIAL_KEYS: [&str; 2] = ["token", "secret"];

/// Whether `key` is a body-credential key (`token` or `secret`).
pub(crate) fn is_credential_key(key: &str) -> bool {
    CREDENTIAL_KEYS.contains(&key)
}

/// Removes `token` and `secret` from `map`, keeping the other keys in order. The one shared step every stored
/// Nightscout record goes through (v1 writes, the stores the v3 facades use, imports), so a credential sent
/// inside a record is never stored or returned (#537).
pub(crate) fn drop_credentials(map: &mut Map<String, Value>) {
    for key in CREDENTIAL_KEYS {
        map.shift_remove(key);
    }
}

/// Checked, compact-serialised unknown fields of one modelled level; `None` = no unknown keys (column NULL).
/// The only way to get the text bound to `jsonb(?)`, so unchecked `extra` can't be written.
/// Not `Clone` on purpose: #126 writers take `&Extra` and bind `as_text()`; the batch path never copies the text
/// (up to 512 KiB per document, 1 MiB for settings).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Extra(Option<String>);

impl Extra {
    /// `level` is the static path of the modelled level (`""` for the document, `"loop"`, `"store.<name>"`), used
    /// only in errors: `""` renders as `the document`, anything else is capped at 128 chars (store names are client
    /// text).
    ///
    /// Drops `token` and `secret` first, at every level ([`drop_credentials`]); there is no way to keep them.
    pub(crate) fn check(
        mut map: Map<String, Value>,
        level: &str,
        budget: &mut ExtraBudget,
    ) -> Result<Extra, ExtraError> {
        drop_credentials(&mut map);
        if map.is_empty() {
            return Ok(Extra(None));
        }
        let limits = budget.limits;
        if has_object_over(&map, limits.keys_per_object) {
            return Err(ExtraError::TooManyKeys {
                level: render_level(level),
                max: limits.keys_per_object,
            });
        }
        // Compact, like `serde_json::to_string`; `len()` counts UTF-8 bytes. Serialising before the size check is
        // bounded by the 16 MiB body cap and runs inside `spawn_blocking` (#126 contract).
        let text = Value::Object(map).to_string();
        if text.len() > limits.level_bytes {
            return Err(ExtraError::LevelTooLarge {
                level: render_level(level),
                max: limits.level_bytes,
            });
        }
        let used = budget.used + text.len();
        if used > limits.document_bytes {
            return Err(ExtraError::DocumentTooLarge {
                max: limits.document_bytes,
            });
        }
        budget.used = used;
        Ok(Extra(Some(text)))
    }

    pub(crate) fn as_text(&self) -> Option<&str> {
        self.0.as_deref()
    }

    /// No unknown keys. Empty profile companions use this when a store or item has no Nightscout leftovers.
    #[cfg(test)]
    pub(crate) fn none() -> Self {
        Self(None)
    }

    /// The checked text, moved out (a merged `extra` is written once and dropped).
    pub(crate) fn into_text(self) -> Option<String> {
        self.0
    }
}

/// Whether `map` or any object nested in it (through objects and arrays) has more than `max` keys. Iterative, with
/// an explicit stack, so it doesn't rely on the caller's depth check.
pub(crate) fn has_object_over(map: &Map<String, Value>, max: usize) -> bool {
    let mut stack: Vec<&Value> = Vec::new();
    let mut current = Some(map);
    loop {
        if let Some(object) = current.take() {
            if object.len() > max {
                return true;
            }
            stack.extend(object.values());
        }
        match stack.pop() {
            None => return false,
            Some(Value::Object(object)) => current = Some(object),
            Some(Value::Array(items)) => stack.extend(items),
            Some(_) => {}
        }
    }
}

fn render_level(level: &str) -> String {
    if level.is_empty() {
        "the document".to_owned()
    } else {
        cap_text(level)
    }
}

/// `level` holds the rendered name (`the document`, or the capped level path).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ExtraError {
    #[error("unknown fields in {level} exceed {max} bytes")]
    LevelTooLarge { level: String, max: usize },
    #[error("unknown fields exceed {max} bytes in one document")]
    DocumentTooLarge { max: usize },
    #[error("an object in the unknown fields in {level} has more than {max} keys")]
    TooManyKeys { level: String, max: usize },
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::pipeline::parse::parse_body;

    fn map(value: Value) -> Map<String, Value> {
        match value {
            Value::Object(map) => map,
            other => panic!("not an object: {other}"),
        }
    }

    /// `{"k":"<s>"}` whose compact text is exactly `bytes` long.
    fn sized(bytes: usize) -> Map<String, Value> {
        let overhead = r#"{"k":""}"#.len();
        map(json!({ "k": "x".repeat(bytes - overhead) }))
    }

    fn keys(n: usize) -> Map<String, Value> {
        (0..n).map(|i| (format!("k{i}"), json!(0))).collect()
    }

    fn check(map: Map<String, Value>, level: &str) -> Result<Extra, ExtraError> {
        Extra::check(map, level, &mut ExtraBudget::new(&EXTRA_LIMITS))
    }

    #[test]
    fn empty_map_is_none() {
        let extra = check(Map::new(), "").expect("empty");
        assert_eq!(extra, Extra(None));
        assert_eq!(extra.as_text(), None);
    }

    #[test]
    fn text_is_compact_and_ordered() {
        let extra = check(map(json!({"xDrip":{"a":1}})), "").expect("small");
        assert_eq!(extra.as_text(), Some(r#"{"xDrip":{"a":1}}"#));
        let extra = check(map(json!({"b":1,"a":2})), "").expect("small");
        assert_eq!(extra.as_text(), Some(r#"{"b":1,"a":2}"#));
    }

    #[test]
    fn level_size_is_exact() {
        let extra = check(sized(131_072), "loop").expect("exactly the level cap");
        assert_eq!(extra.as_text().map(str::len), Some(131_072));
        assert_eq!(
            check(sized(131_073), "loop"),
            Err(ExtraError::LevelTooLarge {
                level: "loop".to_owned(),
                max: 131_072
            })
        );
    }

    #[test]
    fn document_budget_adds_levels() {
        let mut budget = ExtraBudget::new(&EXTRA_LIMITS);
        for level in ["", "loop", "pump", "uploader"] {
            Extra::check(sized(120 * 1024), level, &mut budget).expect("within 512 KiB");
        }
        assert_eq!(
            Extra::check(sized(120 * 1024), "openaps", &mut budget),
            Err(ExtraError::DocumentTooLarge { max: 524_288 })
        );
    }

    #[test]
    fn key_count_is_exact() {
        assert!(check(keys(256), "loop").is_ok());
        assert_eq!(
            check(keys(257), "loop"),
            Err(ExtraError::TooManyKeys {
                level: "loop".to_owned(),
                max: 256
            })
        );
    }

    #[test]
    fn key_count_applies_at_any_depth() {
        let deep = json!({ "a": [{ "b": Value::Object(keys(257)) }] });
        assert_eq!(
            check(map(deep), ""),
            Err(ExtraError::TooManyKeys {
                level: "the document".to_owned(),
                max: 256
            })
        );
    }

    #[test]
    fn settings_limits() {
        let mut budget = ExtraBudget::new(&SETTINGS_EXTRA_LIMITS);
        assert!(Extra::check(sized(600 * 1024), "", &mut budget).is_ok());
        let mut budget = ExtraBudget::new(&SETTINGS_EXTRA_LIMITS);
        assert_eq!(
            Extra::check(keys(4_097), "", &mut budget),
            Err(ExtraError::TooManyKeys {
                level: "the document".to_owned(),
                max: 4_096
            })
        );
    }

    #[test]
    fn size_counts_bytes_not_chars() {
        // 65 536 chars, 131 072 bytes, plus the JSON around it.
        let err =
            check(map(json!({ "k": "é".repeat(65_536) })), "loop").expect_err("over in bytes");
        assert!(matches!(err, ExtraError::LevelTooLarge { .. }), "{err:?}");
    }

    #[test]
    fn level_name_is_capped() {
        let level = format!("store.{}", "n".repeat(500));
        let err = check(sized(131_073), &level).expect_err("over-size");
        let ExtraError::LevelTooLarge { level, .. } = err else {
            panic!("expected LevelTooLarge, got {err:?}");
        };
        assert_eq!(level.chars().count(), 128);
        assert!(level.starts_with("store.n"));
        assert!(level.ends_with('…'));
    }

    #[test]
    fn empty_level_is_the_document() {
        let err = check(sized(131_073), "").expect_err("over-size");
        assert_eq!(
            err.to_string(),
            "unknown fields in the document exceed 131072 bytes"
        );
    }

    #[test]
    fn drop_credentials_removes_both_whatever_the_value_and_keeps_order() {
        for value in [
            json!("tok-canary-537"),
            json!(5),
            json!({"a": 1}),
            Value::Null,
        ] {
            let mut doc =
                map(json!({"a": 1, "token": value.clone(), "b": 2, "secret": value, "c": 3}));
            drop_credentials(&mut doc);
            let keys: Vec<&str> = doc.keys().map(String::as_str).collect();
            assert_eq!(keys, ["a", "b", "c"]);
        }
        let mut plain = map(json!({"b": 1, "a": 2}));
        drop_credentials(&mut plain);
        assert_eq!(Value::Object(plain).to_string(), r#"{"b":1,"a":2}"#);
    }

    #[test]
    fn check_drops_credentials_at_the_document_and_nested_levels() {
        for level in ["", "store.Default"] {
            let sent = json!({"xDripCustom": {"token": "nested"}, "token": "tok-canary-537", "secret": "sec-canary-537", "z": [1]});
            let extra = check(map(sent), level).expect("small");
            assert_eq!(
                extra.as_text(),
                Some(r#"{"xDripCustom":{"token":"nested"},"z":[1]}"#),
                "{level}"
            );
        }
    }

    #[test]
    fn check_of_credentials_only_is_none() {
        let extra = check(
            map(json!({"token": "tok-canary-537", "secret": "sec-canary-537"})),
            "",
        )
        .expect("small");
        assert_eq!(extra, Extra(None));
    }

    #[test]
    fn credentials_do_not_count_towards_the_level_cap() {
        let mut doc = sized(131_072);
        doc.insert("token".to_owned(), json!("x".repeat(1_000)));
        let extra = check(doc, "loop").expect("credential dropped before sizing");
        assert_eq!(extra.as_text().map(str::len), Some(131_072));
    }

    #[test]
    fn big_integers_keep_digits_and_huge_ones_become_doubles() {
        let value = parse_body(br#"{"a":9007199254740993,"b":100000000000000000000,"c":0.000001}"#)
            .expect("valid");
        let extra = check(map(value), "").expect("small");
        // KD-11: the exact strings ADR 0006 §8 quotes.
        assert_eq!(
            extra.as_text(),
            Some(r#"{"a":9007199254740993,"b":1e+20,"c":1e-6}"#)
        );
    }
}
