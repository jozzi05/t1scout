//! The Nightscout document of a device status, as the v1 reads answer it.
//!
//! The document is the stored `original` (KD-42, sanitised at write) with the server's keys laid over it: `_id`
//! (the stored ns id), `created_at` (the normalised UTC ISO form of `recorded_at`), `utcOffset`, `srvModified` and
//! `srvCreated` (epoch ms). A key `original` already holds keeps its position (`preserve_order`); a new one is
//! appended. Child values are not read from their tables: `original` holds them as sent. No `deNormalizeDates`
//! (v1-devicestatus-005): that Nightscout setting defaults to off, and t1scout behaves as "off".

use serde_json::{Map, Value};
use t1scout_core::devicestatus::DeviceStatusHead;

use super::query::NsDevicestatusJoinRow;
use crate::doc::iso_utc;
use crate::pipeline::extra::drop_credentials;

/// The stored document of a device status for the v1 reads. `utcOffset` comes from its column (every v1 write sets
/// it); `srvModified` / `srvCreated` come from the row and are omitted when NULL (a client-sent stamp never reaches
/// `original`). A soft-deleted row gets `isValid: false` (only `find[isValid]` reads return those). A core row without
/// its Nightscout companion (never written through Nightscout) renders the typed parent only, without `_id`. A stored
/// `original` that is not a JSON object is a bug: the row renders without it and the failure is logged at `error`.
pub(crate) fn from_stored(core: &DeviceStatusHead, ns: Option<&NsDevicestatusJoinRow>) -> Value {
    let DeviceStatusHead {
        id: _,
        modified_at,
        server_created_at,
        deleted_at,
        recorded_at,
        utc_offset,
    } = core;
    let mut map = ns.map(original).unwrap_or_default();
    if let Some(ns) = ns {
        map.insert("_id".to_owned(), Value::from(ns.ns_id.as_str()));
    }
    map.insert(
        "created_at".to_owned(),
        Value::String(iso_utc(recorded_at.get().get())),
    );
    if let Some(offset) = utc_offset {
        map.insert("utcOffset".to_owned(), Value::from(offset.get()));
    }
    if let Some(at) = modified_at {
        map.insert("srvModified".to_owned(), Value::from(at.get()));
    }
    if let Some(at) = server_created_at {
        map.insert("srvCreated".to_owned(), Value::from(at.get()));
    }
    if deleted_at.is_some() {
        map.insert("isValid".to_owned(), Value::Bool(false));
    }
    Value::Object(map)
}

/// The stored `original` as a map without top-level `token` / `secret` (rows stored before KD-97); empty (and
/// logged) when it is not a JSON object.
fn original(ns: &NsDevicestatusJoinRow) -> Map<String, Value> {
    match serde_json::from_str::<Map<String, Value>>(&ns.original) {
        Ok(mut map) => {
            drop_credentials(&mut map);
            map
        }
        Err(_) => {
            tracing::error!(
                variant = "Original",
                "stored device-status original is not a JSON object"
            );
            Map::new()
        }
    }
}

#[cfg(test)]
#[path = "render_tests.rs"]
mod tests;
