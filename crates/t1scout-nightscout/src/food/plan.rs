//! Dedup winner among identifier-less rows: `{identifier:-1, _id:-1}` is `id_kind ASC`, then `ns_id DESC`.
//! Arm (b) has at most one row (`ns_id_match` unique), so this is a compare, not a sort of a large set.

use super::sql::IdentifyingRow;

/// First row in `{_id:-1}` order among identifier-less candidates. Empty → `None`.
pub(super) fn winner(rows: Vec<IdentifyingRow>) -> Option<IdentifyingRow> {
    rows.into_iter().max_by(|a, b| {
        a.ns_id
            .id_kind()
            .cmp(&b.ns_id.id_kind())
            .reverse()
            .then_with(|| a.ns_id.as_str().cmp(b.ns_id.as_str()))
    })
}
