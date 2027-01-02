//! Test helpers that compare a v1 answer with the recorded Nightscout answer of a compatibility case
//! (`compat/recorded/`), normalised as the compatibility runner does.

use std::collections::HashMap;

use serde_json::{Value, json};

/// The case file and its recording, as JSON.
macro_rules! recorded_case {
    ($dir:literal, $id:literal) => {
        $crate::v1::parity_tests::parse(
            include_str!(concat!(
                "../../../../compat/cases/v1/",
                $dir,
                "/",
                $id,
                ".json"
            )),
            include_str!(concat!(
                "../../../../compat/recorded/nightscout-15.0.9/",
                $id,
                ".json"
            )),
        )
    };
}
pub(super) use recorded_case;

pub(super) fn parse(case: &str, recorded: &str) -> (Value, Value) {
    (
        serde_json::from_str(case).expect("case"),
        serde_json::from_str(recorded).expect("recording"),
    )
}

/// `body` with `<server-time>` for server stamps, `<id:N>` for ids the case's `setup` did not send (in order) and
/// `<ignored>` for the case's `ignoreKeys`. One document or an array; a document may have no `_id`.
pub(super) fn normalise(mut body: Value, case: &Value) -> Value {
    let sent: Vec<&str> = case["setup"]
        .as_object()
        .into_iter()
        .flat_map(|setup| setup.values())
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(|doc| doc["_id"].as_str())
        .collect();
    let ignored: Vec<&str> = case["normalise"]["ignoreKeys"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let mut seen: HashMap<String, usize> = HashMap::new();
    let docs = match &mut body {
        Value::Array(docs) => docs.as_mut_slice(),
        doc => std::slice::from_mut(doc),
    };
    for map in docs.iter_mut().filter_map(Value::as_object_mut) {
        for (key, value) in map.iter_mut() {
            if ignored.contains(&key.as_str()) {
                *value = json!("<ignored>");
            } else if matches!(key.as_str(), "srvModified" | "srvCreated") {
                *value = json!("<server-time>");
            } else if key == "_id"
                && let Some(id) = value.as_str().filter(|id| !sent.contains(id))
            {
                let next = seen.len() + 1;
                let n = *seen.entry(id.to_owned()).or_insert(next);
                *value = json!(format!("<id:{n}>"));
            }
        }
    }
    body
}
