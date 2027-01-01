//! The Nightscout document of a treatment, as v1 answers it.
//!
//! Every modelled column maps to its Nightscout name (the inverse of the v1 `find` allow-list). Numbers follow
//! [`json_real`] (`20`, not `20.0`), `created_at` is the normalised UTC ISO form, `date` / `srvModified` /
//! `srvCreated` are epoch ms. `glucose` is the value as sent, next to the `units` text as sent; targets are the stored
//! mg/dL values. The unknown fields of `extra` are merged last and never replace a modelled key. Key order is not
//! significant (the compatibility comparison ignores it). No `deNormalizeDates` (v1-treatments-008): that Nightscout
//! setting defaults to off, and t1scout behaves as "off".
//!
//! [`from_written`] renders the POST / PUT answer (v1-treatments-032, 041); [`from_stored`] a stored treatment for the
//! v1 reads (v1-treatments-007). The row structs are destructured without `..`: a new column is a compile error here.

use serde_json::{Map, Number, Value};
use t1scout_core::number::FiniteF64;
use t1scout_core::time::DocInstant;
use t1scout_core::treatments::{Treatment, TreatmentValues};

use super::doc::{NsTreatmentRow, Rule, V1TreatmentDoc, WrittenTreatment};
use super::plan::client_bit;
use crate::doc::{iso_utc, json_real, merge_extra, put, put_some};

/// The POST / PUT answer for one posted document (a preBolus companion is its own document). A sent value is
/// rendered, a sent `null` stays `null`, an absent field is omitted; `carbs` / `insulin` are not forced to `null`
/// (recorded v1-treatments-021). `identifier` is the one after the carry. `_id` is shown for an inserted row and for
/// an identifier or `_id` replace; a fallback replace without an identifier has none (v1-treatments-032).
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v1 treatments POST and PUT")
)]
pub(crate) fn from_written(written: &WrittenTreatment) -> Value {
    let WrittenTreatment {
        doc,
        row: _,
        ns_id,
        rule,
        created,
        identifier: carried,
        modified_at,
        server_created_at,
    } = written;
    let V1TreatmentDoc {
        dedup: _,
        id: _,
        identifier,
        created_at,
        utc_offset,
        event_type,
        carbs,
        insulin,
        percent,
        relative,
        duration,
        absolute,
        glucose,
        targets,
        pre_bolus,
        notes,
        fat,
        protein,
        rate,
        entered_by,
        glucose_type,
        units,
        profile,
        sync_identifier,
        client_id,
        uuid,
        nsclient_id,
        pump_id,
        pump_serial,
        pump_type,
        profile_plugin,
        date,
        is_announcement,
        app,
        subject,
        modified_by,
        is_read_only,
        read_only,
        readonly,
        is_valid,
        extra,
    } = doc;

    let mut map = Map::new();
    match carried {
        Some(carried) => put_some(&mut map, "identifier", Some(Value::from(carried.as_str()))),
        None => put(&mut map, "identifier", identifier, |t| {
            Value::from(t.as_str())
        }),
    }
    put(&mut map, "eventType", event_type, |t| {
        Value::from(t.as_str())
    });
    map.insert("created_at".to_owned(), iso(*created_at));
    put_some(
        &mut map,
        "utcOffset",
        utc_offset.map(|o| Value::from(o.get())),
    );
    put_some(&mut map, "carbs", carbs.map(json_real));
    put_some(&mut map, "insulin", insulin.map(json_real));
    put_some(&mut map, "percent", percent.map(json_real));
    put_some(&mut map, "relative", relative.map(json_real));
    put_some(&mut map, "duration", duration.map(json_real));
    put_some(&mut map, "absolute", absolute.map(json_real));
    put_some(&mut map, "glucose", glucose.map(|g| json_real(g.value())));
    if let Some(targets) = targets {
        put_some(&mut map, "targetTop", targets.top().map(json_real));
        put_some(&mut map, "targetBottom", targets.bottom().map(json_real));
    }
    put_some(&mut map, "preBolus", pre_bolus.map(json_real));
    put_some(
        &mut map,
        "notes",
        notes.as_ref().map(|t| Value::from(t.as_str())),
    );
    put(&mut map, "fat", fat, |v| json_real(*v));
    put(&mut map, "protein", protein, |v| json_real(*v));
    put(&mut map, "rate", rate, |v| json_real(*v));
    put(&mut map, "enteredBy", entered_by, |t| {
        Value::from(t.as_str())
    });
    put(&mut map, "glucoseType", glucose_type, |t| {
        Value::from(t.as_str())
    });
    put(&mut map, "units", units, |t| Value::from(t.as_str()));
    put(&mut map, "profile", profile, |t| Value::from(t.as_str()));
    put(&mut map, "syncIdentifier", sync_identifier, |t| {
        Value::from(t.as_str())
    });
    put(&mut map, "id", client_id, |t| Value::from(t.as_str()));
    put(&mut map, "uuid", uuid, |t| Value::from(t.as_str()));
    put(&mut map, "NSCLIENT_ID", nsclient_id, |t| {
        Value::from(t.as_str())
    });
    put(&mut map, "pumpId", pump_id, |v| Value::from(*v));
    put(&mut map, "pumpSerial", pump_serial, |t| {
        Value::from(t.as_str())
    });
    put(&mut map, "pumpType", pump_type, |t| Value::from(t.as_str()));
    put(&mut map, "profilePlugin", profile_plugin, |t| {
        Value::from(t.as_str())
    });
    put(&mut map, "date", date, |d| Value::from(ms(*d)));
    put(&mut map, "isAnnouncement", is_announcement, |b| {
        Value::Bool(*b)
    });
    put(&mut map, "app", app, |t| Value::from(t.as_str()));
    put(&mut map, "subject", subject, |t| Value::from(t.as_str()));
    put(&mut map, "modifiedBy", modified_by, |t| {
        Value::from(t.as_str())
    });
    put(&mut map, "isReadOnly", is_read_only, |b| Value::Bool(*b));
    put(&mut map, "readOnly", read_only, |b| Value::Bool(*b));
    put(&mut map, "readonly", readonly, |b| Value::Bool(*b));
    put(&mut map, "isValid", is_valid, |b| Value::Bool(*b));
    map.insert("srvModified".to_owned(), Value::from(modified_at.get()));
    put_some(
        &mut map,
        "srvCreated",
        server_created_at.map(|at| Value::from(at.get())),
    );
    if *created || matches!(rule, Rule::Identifier | Rule::ObjectId) {
        map.insert("_id".to_owned(), Value::from(ns_id.as_str()));
    }
    merge_extra(&mut map, extra.as_text(), "treatment");
    Value::Object(map)
}

/// The stored document of a treatment for the v1 reads. A NULL column is omitted (storage keeps no difference between
/// a sent `null` and an absent field), except `carbs` and `insulin`, which are always present and `null` when NULL
/// (v1-treatments-007; Nightscout answers `0` for a stored `null`, t1scout `null`). `isValid: false` marks a
/// soft-deleted row (only `find[isValid]` reads return those). A client id imported from a JSON number renders as a
/// number. A core row without its Nightscout companion (never written through Nightscout) has no `_id`.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v1 treatments read")
)]
pub(crate) fn from_stored(core: &Treatment, ns: Option<&NsTreatmentRow>) -> Value {
    let Treatment {
        id: _,
        modified_at,
        server_created_at,
        deleted_at,
        values,
    } = core;
    let TreatmentValues {
        occurred_at,
        utc_offset,
        event_type,
        insulin,
        carbs,
        fat,
        protein,
        duration_min,
        rate,
        percent,
        absolute,
        relative,
        notes,
        author,
        glucose,
        glucose_source,
        targets,
        profile_name,
    } = values;

    let mut map = Map::new();
    let mut extra = None;
    if let Some(row) = ns {
        let NsTreatmentRow {
            ns_id,
            id_kind: _,
            identifier,
            subject,
            modified_by,
            app,
            is_read_only,
            read_only,
            readonly,
            sync_identifier,
            client_id,
            client_uuid,
            nsclient_id,
            client_ids_numeric,
            pump_id,
            pump_serial,
            pump_type,
            profile_plugin,
            is_announcement,
            date_at,
            units_text,
            pre_bolus_min,
            extra: row_extra,
        } = row;
        let client = |field: u8, value: &Option<String>| {
            value
                .as_deref()
                .map(|v| client_id_value(v, client_ids_numeric & client_bit(field) != 0))
        };
        map.insert("_id".to_owned(), Value::from(ns_id.as_str()));
        put_some(
            &mut map,
            "identifier",
            identifier.as_deref().map(Value::from),
        );
        put_some(&mut map, "subject", subject.as_deref().map(Value::from));
        put_some(
            &mut map,
            "modifiedBy",
            modified_by.as_deref().map(Value::from),
        );
        put_some(&mut map, "app", app.as_deref().map(Value::from));
        put_some(&mut map, "isReadOnly", is_read_only.map(Value::Bool));
        put_some(&mut map, "readOnly", read_only.map(Value::Bool));
        put_some(&mut map, "readonly", readonly.map(Value::Bool));
        put_some(&mut map, "syncIdentifier", client(0, sync_identifier));
        put_some(&mut map, "id", client(1, client_id));
        put_some(&mut map, "uuid", client(2, client_uuid));
        put_some(&mut map, "NSCLIENT_ID", client(3, nsclient_id));
        put_some(&mut map, "pumpId", pump_id.map(Value::from));
        put_some(
            &mut map,
            "pumpSerial",
            pump_serial.as_deref().map(Value::from),
        );
        put_some(&mut map, "pumpType", pump_type.as_deref().map(Value::from));
        put_some(
            &mut map,
            "profilePlugin",
            profile_plugin.as_deref().map(Value::from),
        );
        put_some(&mut map, "isAnnouncement", is_announcement.map(Value::Bool));
        put_some(&mut map, "date", date_at.map(|at| Value::from(at.get())));
        put_some(&mut map, "units", units_text.as_deref().map(Value::from));
        put_some(
            &mut map,
            "preBolus",
            pre_bolus_min
                .and_then(|v| FiniteF64::try_from(v).ok())
                .map(json_real),
        );
        extra = row_extra.as_deref();
    }
    put_some(&mut map, "created_at", Some(iso(*occurred_at)));
    put_some(
        &mut map,
        "utcOffset",
        utc_offset.map(|o| Value::from(o.get())),
    );
    put_some(
        &mut map,
        "eventType",
        event_type.as_ref().map(|t| Value::from(t.as_str())),
    );
    map.insert("carbs".to_owned(), carbs.map_or(Value::Null, json_real));
    map.insert("insulin".to_owned(), insulin.map_or(Value::Null, json_real));
    put_some(&mut map, "fat", fat.map(json_real));
    put_some(&mut map, "protein", protein.map(json_real));
    put_some(&mut map, "duration", duration_min.map(json_real));
    put_some(&mut map, "rate", rate.map(json_real));
    put_some(&mut map, "percent", percent.map(json_real));
    put_some(&mut map, "absolute", absolute.map(json_real));
    put_some(&mut map, "relative", relative.map(json_real));
    put_some(
        &mut map,
        "notes",
        notes.as_ref().map(|t| Value::from(t.as_str())),
    );
    put_some(
        &mut map,
        "enteredBy",
        author.as_ref().map(|t| Value::from(t.as_str())),
    );
    put_some(&mut map, "glucose", glucose.map(|g| json_real(g.value())));
    put_some(
        &mut map,
        "glucoseType",
        glucose_source.as_ref().map(|t| Value::from(t.as_str())),
    );
    if let Some(targets) = targets {
        put_some(&mut map, "targetTop", targets.top().map(json_real));
        put_some(&mut map, "targetBottom", targets.bottom().map(json_real));
    }
    put_some(
        &mut map,
        "profile",
        profile_name.as_ref().map(|t| Value::from(t.as_str())),
    );
    put_some(
        &mut map,
        "srvModified",
        modified_at.map(|at| Value::from(at.get())),
    );
    put_some(
        &mut map,
        "srvCreated",
        server_created_at.map(|at| Value::from(at.get())),
    );
    put_some(&mut map, "isValid", deleted_at.map(|_| Value::Bool(false)));
    merge_extra(&mut map, extra, "treatment");
    Value::Object(map)
}

/// A stored client id. With its `client_ids_numeric` bit set, import stored a JSON number's text: render it as that
/// number. Text that doesn't parse as a number stays text.
fn client_id_value(stored: &str, numeric: bool) -> Value {
    if numeric && let Ok(number) = serde_json::from_str::<Number>(stored) {
        return Value::Number(number);
    }
    Value::from(stored)
}

fn ms(instant: DocInstant) -> i64 {
    instant.get().get()
}

fn iso(instant: DocInstant) -> Value {
    Value::String(iso_utc(ms(instant)))
}
