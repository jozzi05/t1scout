//! Shared SQL bind helpers for Nightscout `ns_*` stores.

use std::fmt::Write;

use t1scout_core::id::CoreId;

/// JSON array of lowercase hex core ids for a `json_each` bind.
pub(crate) fn ids_json(ids: &[CoreId]) -> String {
    let mut out = String::from("[");
    for (i, id) in ids.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('"');
        for b in id.as_bytes() {
            let _ = write!(out, "{b:02x}");
        }
        out.push('"');
    }
    out.push(']');
    out
}
