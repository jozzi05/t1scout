//! The Nightscout document of an entry, as v1 answers it.
//!
//! [`from_written`] renders the POST answer (v1-entries-055): the posted document handed back with the server
//! fields. Every modelled field maps to its Nightscout name: a sent value is rendered, a sent `null` stays `null`,
//! an absent field is omitted. Numbers follow [`json_real`] (`104`, not `104.0`), instants are the normalised UTC
//! ISO form (`dateString`, `sysTime`), `date` / `srvModified` / `srvCreated` are epoch ms. `type` and `direction`
//! are the text the client sent. The unknown fields of `extra` (a sent `mills` among them, KD-33) are merged last
//! and never replace a modelled key. Key order is not significant (the compatibility comparison ignores it).

use serde_json::{Map, Value};
use t1scout_core::time::DocInstant;

use super::doc::{Sent, V1EntryDoc, WrittenEntry};
use crate::doc::{iso_utc, json_real, merge_extra};

/// The POST answer for one posted document. Destructured without `..`: a new field is a compile error here.
pub(crate) fn from_written(written: &WrittenEntry) -> Value {
    let WrittenEntry {
        doc,
        row: _,
        ns_id,
        created: _,
        modified_at,
        server_created_at,
    } = written;
    let V1EntryDoc {
        id: _,
        identifier,
        type_text,
        sys_time,
        date,
        date_string,
        utc_offset,
        sgv,
        mbg,
        direction,
        trend,
        trend_rate,
        delta,
        noise,
        filtered,
        unfiltered,
        rssi,
        device,
        slope,
        intercept,
        scale,
        is_calibration,
        client_id,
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
    put(&mut map, "type", type_text, |t| text(t.as_str()));
    put(&mut map, "identifier", identifier, |t| text(t.as_str()));
    put(&mut map, "sgv", sgv, |v| json_real(*v));
    put(&mut map, "mbg", mbg, |v| json_real(*v));
    put(&mut map, "direction", direction, |t| text(t.as_str()));
    put(&mut map, "trend", trend, |v| Value::from(*v));
    put(&mut map, "trendRate", trend_rate, |v| json_real(*v));
    put(&mut map, "delta", delta, |v| json_real(*v));
    put(&mut map, "noise", noise, |v| Value::from(*v));
    put(&mut map, "filtered", filtered, |v| json_real(*v));
    put(&mut map, "unfiltered", unfiltered, |v| json_real(*v));
    put(&mut map, "rssi", rssi, |v| Value::from(*v));
    put(&mut map, "device", device, |t| text(t.as_str()));
    put(&mut map, "slope", slope, |v| json_real(*v));
    put(&mut map, "intercept", intercept, |v| json_real(*v));
    put(&mut map, "scale", scale, |v| json_real(*v));
    put(&mut map, "isCalibration", is_calibration, |b| {
        Value::Bool(*b)
    });
    put(&mut map, "id", client_id, |t| text(t.as_str()));
    put(&mut map, "app", app, |t| text(t.as_str()));
    put(&mut map, "subject", subject, |t| text(t.as_str()));
    put(&mut map, "modifiedBy", modified_by, |t| text(t.as_str()));
    put(&mut map, "isReadOnly", is_read_only, |b| Value::Bool(*b));
    put(&mut map, "readOnly", read_only, |b| Value::Bool(*b));
    put(&mut map, "readonly", readonly, |b| Value::Bool(*b));
    put(&mut map, "isValid", is_valid, |b| Value::Bool(*b));
    put(&mut map, "date", date, |d| Value::from(ms(*d)));
    put(&mut map, "dateString", date_string, |d| iso(*d));
    put(&mut map, "utcOffset", utc_offset, |o| Value::from(o.get()));
    map.insert("sysTime".to_owned(), iso(*sys_time));
    map.insert("srvModified".to_owned(), Value::from(modified_at.get()));
    map.insert("_id".to_owned(), text(ns_id));
    if let Some(stamp) = server_created_at {
        map.insert("srvCreated".to_owned(), Value::from(stamp.get()));
    }
    merge_extra(&mut map, extra.as_text(), "entry");
    Value::Object(map)
}

fn put<T>(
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

fn text(s: &str) -> Value {
    Value::String(s.to_owned())
}

fn ms(instant: DocInstant) -> i64 {
    instant.get().get()
}

fn iso(instant: DocInstant) -> Value {
    Value::String(iso_utc(ms(instant)))
}
