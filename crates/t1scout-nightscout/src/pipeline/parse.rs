//! Step 1 (ADR 0006 §3): parse a request body the way Nightscout's body-parser does, into a bounded `Value`.
//!
//! body-parser 1.20.6 (the version Nightscout 15.0.9 locks) with its default `strict: true`:
//! - raw-body decodes the bytes with iconv-lite 0.4.24, which strips one leading BOM
//!   (`lib/index.js:130-131`, `lib/bom-handling.js:39-40`) and replaces invalid UTF-8 with U+FFFD through Node's
//!   `StringDecoder` (`encodings/internal.js:47-56`). t1scout rejects invalid UTF-8 instead (ADR 0006 §8 KD-15).
//! - a decoded body of length 0 parses to `{}` (`lib/types/json.js:78-83`);
//! - otherwise the first character after `[ \t\n\r]*` must be `{` or `[`, else a strict-mode syntax error
//!   (`lib/types/json.js:40,85-91`); then `JSON.parse`, where a duplicate key keeps its first position and takes the
//!   last value.

use serde::de::{self, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};
use std::fmt;

use super::caps::CapError;
use super::caps::MAX_DEPTH;
use super::error::PipelineError;

/// Most JSON values (objects, arrays and scalars, at any depth) one request body may contain. Bounds the memory of
/// the parsed `Value` before any per-document cap runs (ADR 0006 §7): worst case ≈ 250 MiB (1 Mi single-key objects).
pub(crate) const MAX_BODY_VALUES: usize = 1 << 20;

const BOM: &[u8] = b"\xEF\xBB\xBF";

/// Step 1, with body-parser's strict-mode rules. Returns any object or array; shape checks (object vs array, `{}`)
/// belong to the caller (v1-query-101, v3-common-012). Call only after the permission check (see the module doc of
/// `pipeline`). Error positions count from after the stripped BOM.
pub(crate) fn parse_body(body: &[u8]) -> Result<Value, PipelineError> {
    let body = body.strip_prefix(BOM).unwrap_or(body);
    if body.is_empty() {
        return Ok(Value::Object(Map::new()));
    }
    let text = std::str::from_utf8(body).map_err(|e| syntax_at(body, e.valid_up_to()))?;
    match body
        .iter()
        .position(|b| !matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
    {
        None => return Err(syntax_at(body, body.len() - 1)),
        Some(i) if !matches!(body.get(i), Some(b'{' | b'[')) => return Err(syntax_at(body, i)),
        Some(_) => {}
    }

    let mut state = ParseState {
        values: 0,
        abort: None,
    };
    let mut de = serde_json::Deserializer::from_str(text);
    let parsed = ValueSeed {
        state: &mut state,
        depth: 0,
        doc: None,
        root: true,
    }
    .deserialize(&mut de)
    .and_then(|value| de.end().map(|()| value));
    parsed.map_err(|e| match state.abort {
        Some(Abort::TooManyValues) => PipelineError::BodyTooComplex,
        Some(Abort::TooDeep { doc }) => PipelineError::Cap {
            doc,
            cap: CapError::TooDeep,
        },
        // Our own text, never serde_json's (it can quote the input): ADR 0006 §8 KD-13.
        None => PipelineError::Syntax {
            line: e.line(),
            column: e.column(),
        },
    })
}

/// `Syntax` at byte `index`, in serde_json's convention: only `\n` starts a new line; 1-based line and 1-based byte
/// column within the line.
fn syntax_at(body: &[u8], index: usize) -> PipelineError {
    let before = body.get(..index).unwrap_or(body);
    let line_start = before
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |i| i + 1);
    PipelineError::Syntax {
        line: before.iter().filter(|&&b| b == b'\n').count() + 1,
        column: index - line_start + 1,
    }
}

/// `values` counts every node created so far. `abort` is set before the seed fails with an empty custom error, so
/// the caller maps the failure from this field and never from serde_json's message.
struct ParseState {
    values: usize,
    abort: Option<Abort>,
}

enum Abort {
    TooManyValues,
    TooDeep { doc: Option<usize> },
}

/// Builds the `Value` node by node, replacing serde_json's own `Value` visitor (same result, P16).
/// `depth` = containers above this node within its document (the root array of a v1 body isn't part of a
/// document, so its elements start at 0 again); `doc` = index of the document in a root array.
struct ValueSeed<'s> {
    state: &'s mut ParseState,
    depth: usize,
    doc: Option<usize>,
    root: bool,
}

impl ValueSeed<'_> {
    fn count<E: de::Error>(&mut self) -> Result<(), E> {
        if self.state.values >= MAX_BODY_VALUES {
            return self.abort(Abort::TooManyValues);
        }
        self.state.values += 1;
        Ok(())
    }

    /// A container checks its own depth when it is entered; scalars never fail on depth (as `check_document`).
    fn enter_container<E: de::Error>(&mut self) -> Result<(), E> {
        self.count()?;
        if self.depth + 1 > MAX_DEPTH {
            return self.abort(Abort::TooDeep { doc: self.doc });
        }
        Ok(())
    }

    fn abort<E: de::Error>(&mut self, abort: Abort) -> Result<(), E> {
        self.state.abort = Some(abort);
        Err(E::custom(""))
    }

    fn child(&mut self) -> ValueSeed<'_> {
        ValueSeed {
            state: self.state,
            depth: self.depth + 1,
            doc: self.doc,
            root: false,
        }
    }
}

impl<'de> DeserializeSeed<'de> for ValueSeed<'_> {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for ValueSeed<'_> {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("any JSON value")
    }

    fn visit_bool<E: de::Error>(mut self, v: bool) -> Result<Value, E> {
        self.count()?;
        Ok(Value::Bool(v))
    }

    fn visit_i64<E: de::Error>(mut self, v: i64) -> Result<Value, E> {
        self.count()?;
        Ok(Value::Number(v.into()))
    }

    fn visit_u64<E: de::Error>(mut self, v: u64) -> Result<Value, E> {
        self.count()?;
        Ok(Value::Number(v.into()))
    }

    /// Also integers outside i64/u64, which serde_json reads as `f64` like `JSON.parse` (KD-11).
    fn visit_f64<E: de::Error>(mut self, v: f64) -> Result<Value, E> {
        self.count()?;
        Ok(Number::from_f64(v).map_or(Value::Null, Value::Number))
    }

    fn visit_str<E: de::Error>(mut self, v: &str) -> Result<Value, E> {
        self.count()?;
        Ok(Value::String(v.to_owned()))
    }

    fn visit_string<E: de::Error>(mut self, v: String) -> Result<Value, E> {
        self.count()?;
        Ok(Value::String(v))
    }

    fn visit_unit<E: de::Error>(mut self) -> Result<Value, E> {
        self.count()?;
        Ok(Value::Null)
    }

    fn visit_none<E: de::Error>(self) -> Result<Value, E> {
        self.visit_unit()
    }

    fn visit_some<D: Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        deserializer.deserialize_any(self)
    }

    fn visit_seq<A: SeqAccess<'de>>(mut self, mut seq: A) -> Result<Value, A::Error> {
        let mut items = Vec::new();
        if self.root {
            // A root array's elements are the documents (v1); the array itself is no document level.
            self.count()?;
            while let Some(item) = seq.next_element_seed(ValueSeed {
                state: self.state,
                depth: 0,
                doc: Some(items.len()),
                root: false,
            })? {
                items.push(item);
            }
        } else {
            self.enter_container()?;
            while let Some(item) = seq.next_element_seed(self.child())? {
                items.push(item);
            }
        }
        Ok(Value::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(mut self, mut map: A) -> Result<Value, A::Error> {
        self.enter_container()?;
        let mut object = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            let value = map.next_value_seed(self.child())?;
            // IndexMap: an existing key keeps its position and takes the new value (JSON.parse). The replaced
            // value stays counted (conservative).
            object.insert(key, value);
        }
        Ok(Value::Object(object))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::pipeline::caps::check_document;

    fn keys(value: &Value) -> Vec<&str> {
        value
            .as_object()
            .expect("an object")
            .keys()
            .map(String::as_str)
            .collect()
    }

    fn syntax(line: usize, column: usize) -> PipelineError {
        PipelineError::Syntax { line, column }
    }

    /// `{"a":` × (n − 1), then `leaf` inside the innermost object: `n` nested objects.
    fn nested_objects(n: usize, leaf: &str) -> String {
        format!("{}{leaf}{}", "{\"a\":".repeat(n - 1), "}".repeat(n - 1))
    }

    fn v1_json(err: &PipelineError) -> (u16, Value) {
        let (status, body) = err.v1_body();
        (
            status.as_u16(),
            serde_json::to_value(body).expect("serialisable"),
        )
    }

    fn v3_json(err: &PipelineError) -> (u16, Value) {
        let (status, body) = err.v3_body();
        (
            status.as_u16(),
            serde_json::to_value(body).expect("serialisable"),
        )
    }

    #[test]
    fn duplicate_key_keeps_first_position_last_value() {
        let value = parse_body(br#"{"a":1,"b":2,"a":3}"#).expect("valid");
        assert_eq!(value, json!({"a":3,"b":2}));
        assert_eq!(keys(&value), ["a", "b"]);
    }

    #[test]
    fn key_order_is_kept() {
        let value = parse_body(br#"{"b":1,"a":2}"#).expect("valid");
        assert_eq!(keys(&value), ["b", "a"]);
    }

    #[test]
    fn duplicate_key_inside_array_element() {
        let value = parse_body(br#"[{"sgv":1,"sgv":2}]"#).expect("valid");
        assert_eq!(value, json!([{"sgv":2}]));
    }

    #[test]
    fn duplicate_key_replaces_whole_value() {
        let value = parse_body(br#"{"a":{"x":1},"a":{"y":2}}"#).expect("valid");
        assert_eq!(value, json!({"a":{"y":2}}));
    }

    #[test]
    fn syntax_error_has_position_and_no_input() {
        let err = parse_body(br#"{"secret-value":1,"#).expect_err("truncated");
        assert!(
            matches!(err, PipelineError::Syntax { line: 1, .. }),
            "{err:?}"
        );
        let texts = [
            err.to_string(),
            v1_json(&err).1.to_string(),
            v3_json(&err).1.to_string(),
        ];
        for text in texts {
            assert!(!text.contains("secret"), "{text}");
            assert!(!text.contains("\"{"), "{text}");
            assert!(!text.contains("{\\\""), "{text}");
        }
        assert!(!err.to_string().contains('{'));
    }

    #[test]
    fn lone_surrogate_is_syntax_error() {
        let err = parse_body(br#"{"n":"\ud800"}"#).expect_err("lone surrogate");
        assert!(matches!(err, PipelineError::Syntax { .. }), "{err:?}");
    }

    #[test]
    fn number_beyond_double_range_is_syntax_error() {
        // KD-16: JSON.parse reads these as ±Infinity; we reject them.
        let err = parse_body(br#"{"a":1e400}"#).expect_err("1e400");
        assert_eq!(
            err,
            PipelineError::Syntax {
                line: 1,
                column: 10
            }
        );
        let err = parse_body(br#"{"a":-1e400}"#).expect_err("-1e400");
        assert!(matches!(err, PipelineError::Syntax { .. }), "{err:?}");
        let value = parse_body(br#"{"a":1e-400}"#).expect("underflow parses");
        assert_eq!(value["a"], 0.0);
    }

    #[test]
    fn too_deep_object_body_matches_check_document() {
        let too_deep = PipelineError::Cap {
            doc: None,
            cap: CapError::TooDeep,
        };
        let thirty_three = nested_objects(33, "{}");
        let err = parse_body(thirty_three.as_bytes()).expect_err("33 deep");
        assert_eq!(err, too_deep);
        assert_eq!(v1_json(&err), v1_json(&too_deep));
        assert_eq!(v3_json(&err), v3_json(&too_deep));
        // The same document parsed without our limits fails check_document the same way.
        let unchecked: Value = serde_json::from_str(&thirty_three).expect("serde_json allows 33");
        assert_eq!(check_document(&unchecked), Err(CapError::TooDeep));

        let err = parse_body(nested_objects(1024, "{}").as_bytes()).expect_err("1024 deep");
        assert_eq!(err, too_deep);

        let ok = parse_body(nested_objects(32, "{}").as_bytes()).expect("32 deep, {} leaf");
        assert_eq!(check_document(&ok), Ok(()));
        let ok =
            parse_body(nested_objects(32, r#"{"a":1}"#).as_bytes()).expect("32 deep, scalar leaf");
        assert_eq!(check_document(&ok), Ok(()));
    }

    #[test]
    fn too_deep_document_in_array_names_its_index() {
        let body = format!("[{{}}, {}]", nested_objects(33, "{}"));
        let err = parse_body(body.as_bytes()).expect_err("document 1 is 33 deep");
        assert_eq!(
            err,
            PipelineError::Cap {
                doc: Some(1),
                cap: CapError::TooDeep
            }
        );
        assert_eq!(
            v1_json(&err),
            (
                400,
                json!({"status":400,"message":"Bad Request","description":"document [1] nests deeper than 32 levels"})
            )
        );

        let body = format!("[{}]", nested_objects(32, "{}"));
        let value = parse_body(body.as_bytes()).expect("the root array adds one level");
        let doc = value.get(0).expect("one document");
        assert_eq!(check_document(doc), Ok(()));
    }

    #[test]
    fn floats_round_trip() {
        let value = parse_body(br#"{"max":1.7976931348623157e308,"tenth":0.1}"#).expect("valid");
        assert_eq!(
            value.get("max").and_then(Value::as_f64).map(f64::to_bits),
            Some(f64::MAX.to_bits())
        );
        assert_eq!(
            value.get("tenth").and_then(Value::as_f64).map(f64::to_bits),
            Some(0.1_f64.to_bits())
        );
    }

    #[test]
    fn proto_key_is_ordinary() {
        let value = parse_body(br#"{"__proto__":{"x":1}}"#).expect("valid");
        assert_eq!(keys(&value), ["__proto__"]);
        assert_eq!(value, json!({"__proto__":{"x":1}}));
    }

    #[test]
    fn empty_body_is_empty_object() {
        assert_eq!(parse_body(b""), Ok(json!({})));
        assert_eq!(parse_body(BOM), Ok(json!({})));
    }

    #[test]
    fn whitespace_only_body_is_syntax_error() {
        assert_eq!(parse_body(b" \t\r\n"), Err(syntax(1, 4)));
    }

    #[test]
    fn scalar_body_is_syntax_error() {
        assert_eq!(parse_body(b"5"), Err(syntax(1, 1)));
        assert_eq!(parse_body(br#""abc""#), Err(syntax(1, 1)));
        assert_eq!(parse_body(b"true"), Err(syntax(1, 1)));
        assert_eq!(parse_body(b"null"), Err(syntax(1, 1)));
        assert_eq!(parse_body(b" 5"), Err(syntax(1, 2)));
        assert_eq!(parse_body(b"\n 5"), Err(syntax(2, 2)));

        let err = syntax(1, 1);
        assert_eq!(
            v1_json(&err),
            (
                400,
                json!({"error":{"message":"malformed JSON at line 1 column 1","status":400}})
            )
        );
        assert_eq!(
            v3_json(&err),
            (500, json!({"status":500,"message":"Internal Server Error"}))
        );
    }

    #[test]
    fn one_leading_bom_is_ignored() {
        assert_eq!(parse_body(b"\xEF\xBB\xBF{\"a\":1}"), Ok(json!({"a":1})));
        assert_eq!(
            parse_body(b"\xEF\xBB\xBF\xEF\xBB\xBF{\"a\":1}"),
            Err(syntax(1, 1))
        );
    }

    #[test]
    fn invalid_utf8_is_syntax_error() {
        assert_eq!(parse_body(b"{\"a\":\"\xFF\"}"), Err(syntax(1, 7)));
        assert_eq!(parse_body(b"{\"a\":1}\xC3"), Err(syntax(1, 8)));
        assert_eq!(parse_body(b"{\n\"a\":\"\xFF\"}"), Err(syntax(2, 6)));
    }

    #[test]
    fn value_budget_is_exact() {
        // The root array is one value, so `MAX_BODY_VALUES - 1` zeros fill the budget exactly.
        let zeros = |n: usize| format!("[{}]", vec!["0"; n].join(","));
        let value = parse_body(zeros(MAX_BODY_VALUES - 1).as_bytes()).expect("exactly the budget");
        assert_eq!(value.as_array().map(Vec::len), Some(MAX_BODY_VALUES - 1));
        assert_eq!(
            parse_body(zeros(MAX_BODY_VALUES).as_bytes()),
            Err(PipelineError::BodyTooComplex)
        );
    }

    #[test]
    fn seed_matches_serde_json_for_every_kind() {
        let bodies = [
            r#"[null,true,false,0,-1,-9223372036854775808,18446744073709551615,18446744073709551616,1.5,-0.0]"#,
            r#"{"s":"q\" b\\ s\/ \b \f \n \r \t \u00e9 \ud83d\ude00","raw":"zażółć 😀"}"#,
            r#"{"e":{},"a":[],"m":[{"x":[1,{"y":null}],"z":{}},[[]],"t"],"n":{"k":[true,{"j":-2.5e-3}]}}"#,
        ];
        for body in bodies {
            let ours = parse_body(body.as_bytes()).expect("valid");
            let reference: Value = serde_json::from_str(body).expect("valid");
            assert_eq!(ours, reference, "{body}");
            assert_eq!(
                ours.to_string(),
                reference.to_string(),
                "key order and spelling: {body}"
            );
        }
        let numbers = parse_body(bodies[0].as_bytes()).expect("valid");
        assert!(numbers.get(5).is_some_and(Value::is_i64));
        assert!(numbers.get(6).is_some_and(Value::is_u64));
        assert!(
            numbers.get(7).is_some_and(Value::is_f64),
            "beyond u64 becomes f64"
        );
        assert_eq!(
            numbers.get(9).and_then(Value::as_f64).map(f64::to_bits),
            Some((-0.0_f64).to_bits())
        );
    }
}
