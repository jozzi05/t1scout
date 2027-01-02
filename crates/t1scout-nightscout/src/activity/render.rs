//! The Nightscout document of a stored activity, as v1 GET answers it.
//!
//! Every modelled column maps to its Nightscout name (the inverse of the v1 `find` allow-list). Numbers follow
//! [`json_real`] (`70`, not `70.0`), `created_at` is the normalised UTC ISO form (KD-77). The unknown fields of
//! `extra` are merged last and never replace a modelled key. Activity has no `srvModified` / `srvCreated` in
//! Nightscout, so the stamps are not rendered. The row structs are destructured without `..`: a new column is a
//! compile error here.

use serde_json::{Map, Value};
use t1scout_core::activity::{Activity, ActivityValues};

use super::doc::NsActivityRow;
use crate::doc::{iso_utc, json_real, merge_extra, put_some};

/// The stored document for the v1 read. A NULL column is omitted. `isValid: false` marks a soft-deleted row (listed
/// by default, v1-activity-005). A core row without its Nightscout companion has no `_id`; only v1 writes create
/// activity, so every stored row has one today.
pub(crate) fn from_stored(core: &Activity, ns: Option<&NsActivityRow>) -> Value {
    let Activity {
        id: _,
        modified_at: _,
        server_created_at: _,
        deleted_at,
        values,
    } = core;
    let ActivityValues {
        occurred_at,
        kind,
        bpm,
        steps,
        accuracy,
        heartrate,
        author,
    } = values;

    let mut map = Map::new();
    let mut extra = None;
    if let Some(row) = ns {
        let NsActivityRow {
            ns_id,
            id_kind: _,
            extra: row_extra,
        } = row;
        map.insert("_id".to_owned(), Value::from(ns_id.as_str()));
        extra = row_extra.as_deref();
    }
    map.insert(
        "created_at".to_owned(),
        Value::String(iso_utc(occurred_at.get().get())),
    );
    let text = |t: &Option<t1scout_core::text::BoundedText<1024>>| {
        t.as_ref().map(|t| Value::from(t.as_str()))
    };
    put_some(&mut map, "type", text(kind));
    put_some(&mut map, "bpm", bpm.map(json_real));
    put_some(&mut map, "steps", steps.map(json_real));
    put_some(&mut map, "accuracy", accuracy.map(json_real));
    put_some(&mut map, "heartrate", heartrate.map(json_real));
    put_some(&mut map, "enteredBy", text(author));
    if deleted_at.is_some() {
        map.insert("isValid".to_owned(), Value::Bool(false));
    }
    merge_extra(&mut map, extra, "activity");
    Value::Object(map)
}
