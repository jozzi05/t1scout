//! Per-document traversal caps (ADR 0006 §7), counted like Nightscout's purifier (`lib/server/purifier.js:54-56,
//! 152-155,178-181`): the root container is depth 1 and object 1, arrays count as objects, every object member and
//! every array element counts as a property, a root scalar counts nothing. Sanitising is a separate walk
//! ([`super::sanitise::purify_document`]) so settings and migration can keep this check without purifying.

use serde_json::Value;

use super::sanitise::MAX_MARKUP_UTF16;

/// Most nested containers in one document, the root included (Nightscout: 1024, v1-query-102).
pub(crate) const MAX_DEPTH: usize = 32;
/// Most objects and arrays in one document, the root included (v1-query-102).
pub(crate) const MAX_OBJECTS: usize = 10_240;
/// Most object members plus array elements in one document (v1-query-102).
pub(crate) const MAX_PROPERTIES: usize = 51_200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum CapError {
    #[error("nests deeper than {MAX_DEPTH} levels")]
    TooDeep,
    #[error("has more than {MAX_OBJECTS} objects")]
    TooManyObjects,
    #[error("has more than {MAX_PROPERTIES} properties")]
    TooManyProperties,
    #[error("has more than {MAX_MARKUP_UTF16} markup-bearing text units")]
    MarkupTooLong,
}

/// One document (one element of a v1 array, or the v3 body). Iterative, explicit stack, no recursion. Applies to
/// every collection, `settings` included (KD-14), and to migration (mig-src-004), whose documents don't come
/// through `parse_body`.
pub(crate) fn check_document(doc: &Value) -> Result<(), CapError> {
    let mut counts = Counts::default();
    let mut stack = vec![(doc, 1_usize)];
    while let Some((value, depth)) = stack.pop() {
        // Only containers go on the stack, and only after their parent passed the property cap, so the stack
        // holds at most MAX_PROPERTIES entries.
        let containers = |child: &&Value| child.is_object() || child.is_array();
        match value {
            Value::Object(map) => {
                counts.enter(depth, map.len())?;
                stack.extend(map.values().filter(containers).map(|c| (c, depth + 1)));
            }
            Value::Array(items) => {
                counts.enter(depth, items.len())?;
                stack.extend(items.iter().filter(containers).map(|c| (c, depth + 1)));
            }
            _ => {}
        }
    }
    Ok(())
}

#[derive(Default)]
struct Counts {
    objects: usize,
    properties: usize,
}

impl Counts {
    /// A container at `depth` (root = 1) with `len` members or elements.
    fn enter(&mut self, depth: usize, len: usize) -> Result<(), CapError> {
        if depth > MAX_DEPTH {
            return Err(CapError::TooDeep);
        }
        self.objects += 1;
        if self.objects > MAX_OBJECTS {
            return Err(CapError::TooManyObjects);
        }
        self.properties += len;
        if self.properties > MAX_PROPERTIES {
            return Err(CapError::TooManyProperties);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Map, json};

    use super::*;
    use crate::pipeline::parse::parse_body;

    /// `n` nested objects `{"a":{"a":…{}}}`, built without recursion limits.
    fn nested_objects(n: usize) -> Value {
        let mut value = json!({});
        for _ in 1..n {
            value = json!({ "a": value });
        }
        value
    }

    fn object_with_keys(n: usize) -> Map<String, Value> {
        (0..n).map(|i| (format!("k{i}"), json!(0))).collect()
    }

    #[test]
    fn depth_32_passes() {
        assert_eq!(check_document(&nested_objects(32)), Ok(()));
    }

    #[test]
    fn depth_33_fails() {
        assert_eq!(check_document(&nested_objects(33)), Err(CapError::TooDeep));
    }

    #[test]
    fn arrays_count_for_depth() {
        let mut inner = json!([]);
        for _ in 1..32 {
            inner = json!([inner]);
        }
        assert_eq!(
            check_document(&json!({ "a": inner })),
            Err(CapError::TooDeep)
        );
    }

    #[test]
    fn object_count_is_exact() {
        let with = |n: usize| json!({ "a": vec![json!({}); n] });
        assert_eq!(check_document(&with(10_238)), Ok(()));
        assert_eq!(check_document(&with(10_239)), Err(CapError::TooManyObjects));
    }

    #[test]
    fn property_count_is_exact() {
        assert_eq!(
            check_document(&Value::Object(object_with_keys(51_200))),
            Ok(())
        );
        assert_eq!(
            check_document(&Value::Object(object_with_keys(51_201))),
            Err(CapError::TooManyProperties)
        );
    }

    #[test]
    fn array_elements_count_as_properties() {
        let with = |others: usize| {
            let mut map = object_with_keys(others);
            map.insert("a".to_owned(), json!([1, 2, 3]));
            Value::Object(map)
        };
        assert_eq!(check_document(&with(51_196)), Ok(()));
        assert_eq!(
            check_document(&with(51_197)),
            Err(CapError::TooManyProperties)
        );
    }

    #[test]
    fn empty_object_passes() {
        assert_eq!(check_document(&json!({})), Ok(()));
    }

    #[test]
    fn caps_are_per_document() {
        // Root + array + 10 238 objects = 10 240 objects per document; 20 480 in the body.
        let doc = format!(r#"{{"a":[{}]}}"#, vec!["{}"; 10_238].join(","));
        let body = format!("[{doc},{doc}]");
        let value = parse_body(body.as_bytes()).expect("caps don't apply to the whole body");
        let docs = value.as_array().expect("an array");
        assert_eq!(docs.len(), 2);
        for doc in docs {
            assert_eq!(check_document(doc), Ok(()));
        }
    }

    #[test]
    fn root_scalar_passes() {
        assert_eq!(check_document(&json!(5)), Ok(()));
        assert_eq!(check_document(&json!("x".repeat(1 << 20))), Ok(()));
    }
}
