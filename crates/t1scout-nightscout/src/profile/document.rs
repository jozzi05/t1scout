//! Rebuild a Nightscout profile object from a stored row. Key order is not significant (mig-doc-001).
//! HTTP wrapping stays on the route issue.

use serde_json::{Map, Number, Value};
use t1scout_core::number::FiniteF64;
use t1scout_core::profile::{GlucosePoint, ProfileStore, SchedulePoint};

use super::{NsItemLoaded, NsProfile, NsStoreLoaded};

/// Rebuild the Nightscout profile object from a stored row.
pub(crate) fn to_document(profile: &NsProfile) -> Value {
    let mut doc = Map::new();
    doc.insert(
        "_id".to_owned(),
        Value::String(profile.ns_id.as_str().to_owned()),
    );
    doc.insert(
        "created_at".to_owned(),
        Value::String(iso_utc(profile.core.values.recorded_at.get().get())),
    );
    if let Some(valid_from) = profile.core.values.valid_from {
        doc.insert(
            "startDate".to_owned(),
            Value::String(iso_utc(valid_from.get().get())),
        );
    }
    if let Some(units) = &profile.units_text {
        doc.insert("units".to_owned(), Value::String(units.clone()));
    }
    if let Some(name) = &profile.core.values.default_store {
        doc.insert(
            "defaultProfile".to_owned(),
            Value::String(name.as_str().to_owned()),
        );
    }
    insert_opt_text(&mut doc, "identifier", profile.identifier.as_deref());
    insert_opt_text(&mut doc, "subject", profile.subject.as_deref());
    insert_opt_text(&mut doc, "modifiedBy", profile.modified_by.as_deref());
    insert_opt_text(&mut doc, "app", profile.app.as_deref());
    insert_opt_bool(&mut doc, "isReadOnly", profile.is_read_only);
    insert_opt_bool(&mut doc, "readOnly", profile.read_only);
    insert_opt_bool(&mut doc, "readonly", profile.readonly);
    if profile.core.deleted_at.is_some() {
        doc.insert("isValid".to_owned(), Value::Bool(false));
    }
    let mut stores = Map::new();
    for (store, ns) in profile
        .core
        .values
        .stores
        .iter()
        .zip(profile.stores_ns.iter())
    {
        stores.insert(store.name.as_str().to_owned(), store_document(store, ns));
    }
    doc.insert("store".to_owned(), Value::Object(stores));
    merge_extra(&mut doc, profile.extra.as_deref(), "document");
    Value::Object(doc)
}

fn store_document(store: &ProfileStore, ns: &NsStoreLoaded) -> Value {
    let mut out = Map::new();
    insert_opt_number(&mut out, "dia", store.dia, ns.dia_text.as_deref());
    insert_opt_number(
        &mut out,
        "carbs_hr",
        store.carbs_hr,
        ns.carbs_hr_text.as_deref(),
    );
    insert_opt_number(&mut out, "delay", store.delay, ns.delay_text.as_deref());
    if let Some(timezone) = &store.timezone {
        out.insert(
            "timezone".to_owned(),
            Value::String(timezone.as_str().to_owned()),
        );
    }
    if let Some(units) = &ns.units_text {
        out.insert("units".to_owned(), Value::String(units.clone()));
    }
    out.insert(
        "basal".to_owned(),
        schedule_plain(&store.schedules.basal, &ns.basal),
    );
    out.insert(
        "carbratio".to_owned(),
        schedule_plain(&store.schedules.carbratio, &ns.carbratio),
    );
    out.insert(
        "sens".to_owned(),
        schedule_glucose(&store.schedules.sens, &ns.sens),
    );
    out.insert(
        "target_low".to_owned(),
        schedule_glucose(&store.schedules.target_low, &ns.target_low),
    );
    out.insert(
        "target_high".to_owned(),
        schedule_glucose(&store.schedules.target_high, &ns.target_high),
    );
    merge_extra(&mut out, ns.extra.as_deref(), "store");
    Value::Object(out)
}

fn schedule_plain(points: &[SchedulePoint], items: &[Option<NsItemLoaded>]) -> Value {
    Value::Array(
        points
            .iter()
            .enumerate()
            .map(|(i, point)| {
                item_document(
                    point.seconds.get(),
                    json_real(point.value),
                    items.get(i).and_then(|slot| slot.as_ref()),
                )
            })
            .collect(),
    )
}

fn schedule_glucose(points: &[GlucosePoint], items: &[Option<NsItemLoaded>]) -> Value {
    Value::Array(
        points
            .iter()
            .enumerate()
            .map(|(i, point)| {
                item_document(
                    point.seconds.get(),
                    json_real(point.value.value()),
                    items.get(i).and_then(|slot| slot.as_ref()),
                )
            })
            .collect(),
    )
}

fn item_document(seconds: u32, value: Value, ns: Option<&NsItemLoaded>) -> Value {
    let mut out = Map::new();
    let time = ns
        .and_then(|item| item.time_text.clone())
        .unwrap_or_else(|| canonical_hhmm(seconds));
    out.insert("time".to_owned(), Value::String(time));
    let value = match ns.and_then(|item| item.value_text.as_deref()) {
        Some(text) => Value::String(text.to_owned()),
        None => value,
    };
    out.insert("value".to_owned(), value);
    let time_as_seconds = match ns.and_then(|item| item.time_as_seconds_text.as_deref()) {
        Some(text) => Value::String(text.to_owned()),
        None => Value::Number(Number::from(seconds)),
    };
    out.insert("timeAsSeconds".to_owned(), time_as_seconds);
    if let Some(item) = ns {
        merge_extra(&mut out, item.extra.as_deref(), "item");
    }
    Value::Object(out)
}

pub(super) fn canonical_hhmm(seconds: u32) -> String {
    format!("{:02}:{:02}", seconds / 3600, (seconds / 60) % 60)
}

fn insert_opt_number(
    map: &mut Map<String, Value>,
    key: &str,
    typed: Option<FiniteF64>,
    spelling: Option<&str>,
) {
    if let Some(text) = spelling {
        map.insert(key.to_owned(), Value::String(text.to_owned()));
    } else if let Some(number) = typed {
        map.insert(key.to_owned(), json_real(number));
    }
}

fn json_real(number: FiniteF64) -> Value {
    let x = number.get();
    const MAX_SAFE: f64 = 9_007_199_254_740_992.0;
    if x.fract() == 0.0 && x.abs() <= MAX_SAFE {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "integral finite REAL with |x| <= 2^53 fits i64"
        )]
        {
            Value::Number(Number::from(x as i64))
        }
    } else {
        Number::from_f64(x).map_or(Value::Null, Value::Number)
    }
}

fn insert_opt_text(map: &mut Map<String, Value>, key: &str, value: Option<&str>) {
    if let Some(text) = value {
        map.insert(key.to_owned(), Value::String(text.to_owned()));
    }
}

fn insert_opt_bool(map: &mut Map<String, Value>, key: &str, value: Option<bool>) {
    if let Some(flag) = value {
        map.insert(key.to_owned(), Value::Bool(flag));
    }
}

fn merge_extra(map: &mut Map<String, Value>, extra: Option<&str>, level: &str) {
    let Some(text) = extra else {
        return;
    };
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(extra)) => {
            for (key, value) in extra {
                map.entry(key).or_insert(value);
            }
        }
        _ => {
            debug_assert!(false, "stored extra is a JSON object");
            tracing::warn!(level, "stored extra is not a JSON object");
        }
    }
}

/// UTC ISO-8601 with millisecond precision. Years outside `0..=9999` use the JS `toISOString`
/// expanded form (`-009999-…`). [`DocInstant`] is inside jiff's timestamp range (KD-8).
fn iso_utc(ms: i64) -> String {
    let ts = match jiff::Timestamp::from_millisecond(ms) {
        Ok(ts) => ts,
        Err(_) => {
            debug_assert!(false, "DocInstant milliseconds are inside jiff's range");
            jiff::Timestamp::UNIX_EPOCH
        }
    };
    let dt = jiff::tz::Offset::UTC.to_datetime(ts);
    format!(
        "{}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        iso_year(dt.year()),
        dt.month(),
        dt.day(),
        dt.hour(),
        dt.minute(),
        dt.second(),
        dt.millisecond()
    )
}

fn iso_year(year: i16) -> String {
    if year < 0 {
        format!("-{:06}", year.unsigned_abs())
    } else {
        format!("{year:04}")
    }
}

#[cfg(test)]
mod tests {
    use t1scout_core::time::DocInstant;

    use super::*;

    #[test]
    fn iso_utc_doc_instant_min_uses_js_expanded_year() {
        assert_eq!(iso_utc(DocInstant::MIN), "-009999-01-02T01:59:59.000Z");
    }
}
