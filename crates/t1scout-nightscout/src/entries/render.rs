//! The Nightscout document of an entry, as v1 answers it.
//!
//! [`from_written`] renders the POST answer (v1-entries-055): the posted document handed back with the server
//! fields. Every modelled field maps to its Nightscout name: a sent value is rendered, a sent `null` stays `null`,
//! an absent field is omitted. Numbers follow [`json_real`] (`104`, not `104.0`), instants are the normalised UTC
//! ISO form (`dateString`, `sysTime`), `date` / `srvModified` / `srvCreated` are epoch ms. `type` and `direction`
//! are the text the client sent. The unknown fields of `extra` (a sent `mills` among them, KD-33) are merged last
//! and never replace a modelled key. Key order is not significant (the compatibility comparison ignores it).
//!
//! [`from_stored`] renders a stored entry for the v1 reads, and [`text_cells`] takes the text-format cells from that
//! rendered document.

use serde_json::{Map, Value};
use t1scout_core::entries::{Direction, Entry, EntryKind, EntryValues};
use t1scout_core::time::{DocInstant, EpochMillis};

use super::doc::{NsEntryRow, Sent, V1EntryDoc, WrittenEntry};
use crate::doc::{iso_utc, json_real, merge_extra};
use crate::v1::TextCell;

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

/// The stored document of an entry (v1-entries-022, 040): every column under its Nightscout name, a NULL column
/// omitted (storage keeps no difference between a sent `null` and an absent field). `type` is the sent text, else the
/// kind; `direction` the sent free text, else the arrow; `dateString` and `sysTime` the normalised UTC form of the
/// stored instants; `isValid: false` marks a soft-deleted row (only `find[isValid]` reads return those). `fill` is the
/// `type` an untyped entry is answered with (v1-entries-011). A core row without its Nightscout companion (never
/// written through Nightscout) has no `_id`. The row structs are destructured without `..`: a new column is a compile
/// error here.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v1 entries reads (#143)")
)]
pub(crate) fn from_stored(core: &Entry, ns: Option<&NsEntryRow>, fill: Option<&str>) -> Value {
    let Entry {
        id: _,
        modified_at,
        server_created_at,
        deleted_at,
        values,
    } = core;
    let EntryValues {
        measured_at,
        utc_offset,
        kind,
        sgv_mgdl,
        mbg_mgdl,
        direction,
        trend,
        trend_rate,
        delta,
        noise,
        raw_filtered,
        raw_unfiltered,
        rssi,
        device,
        cal_slope,
        cal_intercept,
        cal_scale,
        is_calibration,
    } = values;

    let mut map = Map::new();
    let (mut sent_type, mut sent_direction, mut extra) = (None, None, None);
    if let Some(row) = ns {
        let NsEntryRow {
            ns_id,
            object_id: _,
            identifier,
            subject,
            modified_by,
            app,
            is_read_only,
            read_only,
            readonly,
            client_id,
            type_text,
            sys_time_at,
            date_string_at,
            direction_text,
            extra: row_extra,
        } = row;
        put_some(&mut map, "_id", Some(text(ns_id)));
        put_some(&mut map, "identifier", identifier.as_deref().map(text));
        put_some(&mut map, "id", client_id.as_deref().map(text));
        put_some(&mut map, "app", app.as_deref().map(text));
        put_some(&mut map, "subject", subject.as_deref().map(text));
        put_some(&mut map, "modifiedBy", modified_by.as_deref().map(text));
        put_some(&mut map, "isReadOnly", is_read_only.map(Value::Bool));
        put_some(&mut map, "readOnly", read_only.map(Value::Bool));
        put_some(&mut map, "readonly", readonly.map(Value::Bool));
        put_some(&mut map, "dateString", date_string_at.map(at_iso));
        put_some(&mut map, "sysTime", sys_time_at.map(at_iso));
        sent_type = type_text.as_deref();
        sent_direction = direction_text.as_deref();
        extra = row_extra.as_deref();
    }
    // Nightscout fills when `!data.type`, so a sent `""` is filled too.
    let type_text = match (sent_type.or(kind.map(EntryKind::as_str)), fill) {
        (None | Some(""), Some(fill)) => Some(fill),
        (stored, _) => stored,
    };
    put_some(&mut map, "type", type_text.map(text));
    put_some(&mut map, "date", Some(Value::from(ms(*measured_at))));
    put_some(
        &mut map,
        "utcOffset",
        utc_offset.map(|o| Value::from(o.get())),
    );
    put_some(&mut map, "sgv", sgv_mgdl.map(json_real));
    put_some(&mut map, "mbg", mbg_mgdl.map(json_real));
    let direction_text = sent_direction.or(direction.map(Direction::as_str));
    put_some(&mut map, "direction", direction_text.map(text));
    put_some(&mut map, "trend", trend.map(Value::from));
    put_some(&mut map, "trendRate", trend_rate.map(json_real));
    put_some(&mut map, "delta", delta.map(json_real));
    put_some(&mut map, "noise", noise.map(Value::from));
    put_some(&mut map, "filtered", raw_filtered.map(json_real));
    put_some(&mut map, "unfiltered", raw_unfiltered.map(json_real));
    put_some(&mut map, "rssi", rssi.map(Value::from));
    put_some(
        &mut map,
        "device",
        device.as_ref().map(|d| text(d.as_str())),
    );
    put_some(&mut map, "slope", cal_slope.map(json_real));
    put_some(&mut map, "intercept", cal_intercept.map(json_real));
    put_some(&mut map, "scale", cal_scale.map(json_real));
    put_some(&mut map, "isCalibration", is_calibration.map(Value::Bool));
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
    merge_extra(&mut map, extra, "entry");
    Value::Object(map)
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v1 entries reads (#143)")
)]
fn put_some(map: &mut Map<String, Value>, key: &str, value: Option<Value>) {
    if let Some(value) = value {
        map.insert(key.to_owned(), value);
    }
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v1 entries reads (#143)")
)]
fn at_iso(at: EpochMillis) -> Value {
    Value::String(iso_utc(at.get()))
}

/// The five text-format cells (`dateString`, `date`, `sgv`, `direction`, `device`, v1-entries-021) of a rendered
/// document, so text rows carry the same values as the JSON body.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v1 entries reads (#143)")
)]
pub(crate) fn text_cells(doc: &Value) -> [TextCell<'_>; 5] {
    ["dateString", "date", "sgv", "direction", "device"].map(|key| match doc.get(key) {
        None => TextCell::Missing,
        Some(Value::Null) => TextCell::Null,
        Some(Value::Number(n)) => TextCell::Number(n),
        Some(Value::String(s)) => TextCell::Text(s),
        // The five keys are modelled fields: a number or a string, never a bool, array or object.
        Some(Value::Bool(_) | Value::Array(_) | Value::Object(_)) => TextCell::Missing,
    })
}
