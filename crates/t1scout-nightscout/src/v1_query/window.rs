//! Default 4-day window and falsy top-level date-field drops.
//!
//! Window: `date_col >= Instant(now − 345_600_000)` when the find has no remaining top-level
//! constraint on the collection date field, no truthy top-level `dateString`, and no truthy
//! top-level `_id`. Same window for Read and Delete. The parser runs no SQL.

use t1scout_core::query::{CmpOp, Column, Filter, Value};
use t1scout_core::time::EpochMillis;

use super::coerce::parse_float;
use super::dates::InstantSrc;
use super::find::V1Collection;
use super::qs::{RawFind, RawNode};

/// Nightscout `deltaAgo` = `2 × TWO_DAYS` (v1-query-060).
pub(crate) const WINDOW_MS: i64 = 345_600_000;

/// Drop falsy top-level date-field equality so the window can replace it.
pub(crate) fn drop_falsy_tops<C: Column>(find: &mut RawFind, collection: &V1Collection<C>) {
    if let Some(RawNode::Leaf(raw)) = find.get(collection.date_field)
        && date_equality_falsy(raw, collection)
    {
        find.remove_top(collection.date_field);
    }
}

/// After [`drop_falsy_tops`], a remaining top-level date field, truthy `dateString`, or truthy `_id` suppresses the window.
pub(crate) fn should_add<C: Column>(find: &RawFind, collection: &V1Collection<C>) -> bool {
    if find.contains_key(collection.date_field) {
        return false;
    }
    // Treatments omit `dateString` from FieldMap (`find[dateString]` → 400), so it is not checked here.
    if collection
        .date_string_field
        .is_some_and(|field| find.get(field).is_some_and(top_truthy))
    {
        return false;
    }
    !find.get("_id").is_some_and(top_truthy)
}

/// JavaScript truthiness of a top-level `find` node: empty string is falsy; objects and lists are truthy.
fn top_truthy(node: &RawNode) -> bool {
    match node {
        RawNode::Leaf(raw) => !raw.is_empty(),
        RawNode::Object(_) | RawNode::List(_) => true,
    }
}

pub(crate) fn bound(now: EpochMillis) -> EpochMillis {
    EpochMillis::new(now.get().saturating_sub(WINDOW_MS))
}

pub(crate) fn filter<C: Column>(collection: &V1Collection<C>, now: EpochMillis) -> Filter<C> {
    Filter::Cmp {
        col: collection.date_col,
        op: CmpOp::Gte,
        value: Value::Instant(bound(now)),
    }
}

/// Append the window. An empty `And` (no predicates) becomes the window leaf alone.
pub(crate) fn add<C>(filter: Filter<C>, window: Filter<C>) -> Filter<C> {
    match filter {
        Filter::And(parts) if parts.is_empty() => window,
        Filter::And(mut parts) => {
            parts.push(window);
            Filter::And(parts)
        }
        other => Filter::And(vec![other, window]),
    }
}

fn date_equality_falsy<C: Column>(raw: &str, collection: &V1Collection<C>) -> bool {
    match instant_src_of(collection, collection.date_field) {
        Some(InstantSrc::NsNumber) => ns_number_falsy(raw),
        Some(InstantSrc::NsDate) => raw.is_empty(),
        None => {
            debug_assert!(false, "date_field missing from instant_src");
            false
        }
    }
}

fn instant_src_of<C: Column>(collection: &V1Collection<C>, name: &str) -> Option<InstantSrc> {
    collection
        .instant_src
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, src)| *src)
}

/// JavaScript falsiness of the NsNumber `parseFloat` result: NaN and ±0.
fn ns_number_falsy(raw: &str) -> bool {
    match parse_float(raw) {
        None => true,
        Some(n) => n == 0.0 || n.is_nan(),
    }
}
