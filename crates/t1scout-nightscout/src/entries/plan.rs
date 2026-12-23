//! Pure write planning for v1 entries (v1-entries-052…055): which posted document goes into which row, and what each
//! row's `$set` is. No I/O: the store passes in the lookup results (keys and ids only, never stored values).
//!
//! Documents are walked in request order, as upstream's `bulkWrite(ops, {ordered: true})` applies them
//! (`lib/server/entries.js:198-199` at `c6a0d8e`). A typed document (non-empty `type`) is matched on its key
//! (`sysTime`, `type`): first among the rows this request already touched, then among stored rows. An untyped one is
//! matched on its `_id` (`lib/server/entries.js:301-318`). Unmatched documents insert.

use std::collections::HashMap;
use std::collections::hash_map::Entry as MapEntry;

use serde_json::{Map, Value};
use t1scout_core::entries::{
    Change, Direction, EntryKind, EntryPatch, EntryValues, EntryWrite, Validity,
};
use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::text::BoundedText;
use t1scout_core::time::DocInstant;

use super::NsEntriesError;
use super::doc::{NsId, Sent, V1EntryDoc};
use crate::ids::{NsIdSource, ns_id_lookup_key};
use crate::pipeline::extra::{EXTRA_LIMITS, Extra, ExtraBudget};

/// A stored row a lookup returned: its ids, its key and the size of its `extra`, nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StoredRow {
    pub(crate) entry_id: CoreId,
    pub(crate) ns_id: String,
    pub(crate) sys_time_at: Option<i64>,
    pub(crate) type_text: Option<String>,
    /// `length(extra)`: bytes of the stored JSONB, 0 when NULL.
    pub(crate) extra_len: usize,
}

/// The `ns_entries` columns a write can change (`ns_id`, `id_kind` and `extra` are never in it).
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct NsPatch {
    pub(crate) identifier: Change<Option<BoundedText<1024>>>,
    pub(crate) subject: Change<Option<BoundedText<256>>>,
    pub(crate) modified_by: Change<Option<BoundedText<256>>>,
    pub(crate) app: Change<Option<BoundedText<1024>>>,
    pub(crate) is_read_only: Change<Option<bool>>,
    pub(crate) read_only: Change<Option<bool>>,
    pub(crate) readonly: Change<Option<bool>>,
    pub(crate) client_id: Change<Option<BoundedText<1024>>>,
    pub(crate) type_text: Change<Option<BoundedText<1024>>>,
    pub(crate) sys_time_at: Change<Option<DocInstant>>,
    pub(crate) date_string_at: Change<Option<DocInstant>>,
    pub(crate) direction_text: Change<Option<BoundedText<1024>>>,
}

/// The `extra` of an inserted row.
#[derive(Debug, PartialEq)]
pub(crate) enum RowExtra {
    None,
    /// The one document of the row with unknown fields: bound from it, never copied.
    Doc(usize),
    /// Several documents' unknown fields, folded and checked.
    Folded(Extra),
}

#[derive(Debug, PartialEq)]
pub(crate) enum NsWrite {
    Insert {
        entry_id: CoreId,
        ns_id: NsId,
        patch: NsPatch,
        extra: RowExtra,
    },
    Patch {
        entry_id: CoreId,
        patch: NsPatch,
    },
}

/// The incoming unknown fields of a merged stored row.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Incoming {
    Doc(usize),
    /// Several documents folded, not yet checked (the check runs on the merged result).
    Folded(String),
}

/// A stored row whose `extra` takes incoming unknown fields (`$set`, shallow).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ExtraMerge {
    pub(crate) entry_id: CoreId,
    pub(crate) stored_len: usize,
    pub(crate) incoming: Incoming,
    pub(crate) incoming_len: usize,
    /// The last document folded into the row: named by a cap error.
    pub(crate) doc: usize,
}

/// Where a posted document went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Slot {
    pub(crate) row: usize,
    pub(crate) created: bool,
}

/// Row `i` of the plan is `core[i]` and `ns[i]`, stored under `ns_ids[i]`, written with stamp `i` of the block.
#[derive(Debug, PartialEq)]
pub(crate) struct WritePlan {
    pub(crate) core: Vec<EntryWrite>,
    pub(crate) ns: Vec<NsWrite>,
    pub(crate) ns_ids: Vec<String>,
    pub(crate) extra_merges: Vec<ExtraMerge>,
    /// One per posted document, in request order.
    pub(crate) slots: Vec<Slot>,
}

type Key = (i64, String);

enum Target {
    /// `measured_at`: from the inserting document (`date`, else `dateString`), unless a later one sets `date`.
    Insert {
        id: CoreId,
        ns_id: NsId,
        measured_at: DocInstant,
    },
    Stored(StoredRow),
}

struct RowPlan {
    target: Target,
    core: EntryPatch,
    ns: NsPatch,
    validity: Validity,
    /// The row's key after the documents folded so far (stored values where none changed it).
    sys_time: Option<i64>,
    type_text: Option<String>,
    extra_docs: Vec<usize>,
    last_doc: usize,
}

impl RowPlan {
    fn key(&self) -> Option<Key> {
        let t = self.type_text.as_ref().filter(|t| !t.is_empty())?;
        Some((self.sys_time?, t.clone()))
    }

    /// `$set` of one document into the row (v1-entries-052, ADR 0006 §8 `null` → absent).
    fn fold(&mut self, doc: &V1EntryDoc, index: usize) {
        let (c, n) = (&mut self.core, &mut self.ns);
        // `date: null` or absent keeps `measured_at` (KD-19).
        if let Sent::Value(date) = doc.date {
            c.measured_at = Change::Set(date);
        }
        doc.utc_offset.apply(&mut c.utc_offset);
        match &doc.type_text {
            Sent::Absent => {}
            Sent::Null => {
                c.kind = Change::Set(None);
                n.type_text = Change::Set(None);
                self.type_text = None;
            }
            Sent::Value(t) => {
                c.kind = Change::Set(Some(EntryKind::from_type_text(t.as_str())));
                n.type_text = Change::Set(Some(t.clone()));
                self.type_text = Some(t.as_str().to_owned());
            }
        }
        doc.sgv.apply(&mut c.sgv_mgdl);
        doc.mbg.apply(&mut c.mbg_mgdl);
        apply_direction(&doc.direction, &mut c.direction, &mut n.direction_text);
        doc.trend.apply(&mut c.trend);
        doc.trend_rate.apply(&mut c.trend_rate);
        doc.delta.apply(&mut c.delta);
        doc.noise.apply(&mut c.noise);
        doc.filtered.apply(&mut c.raw_filtered);
        doc.unfiltered.apply(&mut c.raw_unfiltered);
        doc.rssi.apply(&mut c.rssi);
        doc.device.apply(&mut c.device);
        doc.slope.apply(&mut c.cal_slope);
        doc.intercept.apply(&mut c.cal_intercept);
        doc.scale.apply(&mut c.cal_scale);
        doc.is_calibration.apply(&mut c.is_calibration);
        doc.identifier.apply(&mut n.identifier);
        doc.subject.apply(&mut n.subject);
        doc.modified_by.apply(&mut n.modified_by);
        doc.app.apply(&mut n.app);
        doc.is_read_only.apply(&mut n.is_read_only);
        doc.read_only.apply(&mut n.read_only);
        doc.readonly.apply(&mut n.readonly);
        doc.client_id.apply(&mut n.client_id);
        doc.date_string.apply(&mut n.date_string_at);
        n.sys_time_at = Change::Set(Some(doc.sys_time));
        self.sys_time = Some(doc.sys_time.get().get());
        // Re-posting restores a soft-deleted entry unless `isValid: false` is sent (v1-entries-053).
        self.validity = if doc.is_valid == Sent::Value(false) {
            Validity::Deleted
        } else {
            Validity::Valid
        };
        if doc.extra.as_text().is_some() {
            self.extra_docs.push(index);
        }
        self.last_doc = index;
    }
}

/// The `direction` / `direction_text` pair, the same for insert and merge: a standard spelling sets `direction` and
/// clears the text, any other text sets `other` and keeps the text, `null` clears both, absent keeps both.
pub(crate) fn apply_direction(
    sent: &Sent<BoundedText<1024>>,
    direction: &mut Change<Option<Direction>>,
    text: &mut Change<Option<BoundedText<1024>>>,
) {
    match sent {
        Sent::Absent => {}
        Sent::Null => {
            *direction = Change::Set(None);
            *text = Change::Set(None);
        }
        Sent::Value(s) => {
            let d = Direction::from_text(s.as_str());
            *direction = Change::Set(Some(d));
            *text = Change::Set((d == Direction::Other).then(|| s.clone()));
        }
    }
}

/// Plans one v1 write. `key_hits` holds at most one stored row per key (the oldest, KD-18); `id_hits` the stored rows
/// whose `ns_id_match` equals a posted ObjectId.
///
/// Errors (all before any write): `DuplicateId` when a typed document would insert under an `_id` that is stored or
/// was inserted earlier in the request; `MissingDate` when an inserting document has neither `date` nor
/// `dateString` (KD-20); `Extra` when several documents' unknown fields folded into one new row exceed a cap.
#[expect(
    clippy::indexing_slicing,
    reason = "row indices come from this function's own maps over `rows`"
)]
pub(crate) fn plan_v1(
    docs: &[V1EntryDoc],
    key_hits: Vec<StoredRow>,
    id_hits: Vec<StoredRow>,
    ids: &IdSource,
    ns_ids: &NsIdSource,
) -> Result<WritePlan, NsEntriesError> {
    let key_hits: HashMap<Key, StoredRow> = key_hits
        .into_iter()
        .filter_map(|hit| Some(((hit.sys_time_at?, hit.type_text.clone()?), hit)))
        .collect();
    let id_hits: HashMap<String, StoredRow> = id_hits
        .into_iter()
        .map(|hit| (ns_id_lookup_key(&hit.ns_id).into_owned(), hit))
        .collect();
    let mut rows: Vec<RowPlan> = Vec::new();
    let mut by_key: HashMap<Key, usize> = HashMap::new();
    let mut by_id: HashMap<String, usize> = HashMap::new();
    let mut by_entry: HashMap<CoreId, usize> = HashMap::new();
    let mut slots = Vec::with_capacity(docs.len());

    for (index, doc) in docs.iter().enumerate() {
        let client_id = doc.id.map(|id| id.to_hex());
        let mut stored = None;
        let mut row = None;
        if let Some(t) = doc.key_type() {
            let key = (doc.sys_time.get().get(), t.to_owned());
            row = by_key.get(&key).copied();
            if row.is_none() {
                // A stored row this request already re-keyed is in `by_entry` but not under this key: skipped (KD-21).
                stored = key_hits
                    .get(&key)
                    .filter(|hit| !by_entry.contains_key(&hit.entry_id));
                if stored.is_none()
                    && let Some(x) = &client_id
                    && (by_id.contains_key(x) || id_hits.contains_key(x))
                {
                    return Err(NsEntriesError::DuplicateId);
                }
            }
        } else if let Some(x) = &client_id {
            row = by_id.get(x).copied();
            if row.is_none() {
                stored = id_hits.get(x);
            }
        }
        if let Some(hit) = stored {
            row = Some(match by_entry.get(&hit.entry_id) {
                Some(&r) => r,
                None => {
                    let r = rows.len();
                    let plan = RowPlan {
                        target: Target::Stored(hit.clone()),
                        core: EntryPatch::default(),
                        ns: NsPatch::default(),
                        validity: Validity::Valid,
                        sys_time: hit.sys_time_at,
                        type_text: hit.type_text.clone(),
                        extra_docs: Vec::new(),
                        last_doc: index,
                    };
                    if let Some(key) = plan.key() {
                        by_key.entry(key).or_insert(r);
                    }
                    rows.push(plan);
                    by_entry.insert(hit.entry_id, r);
                    by_id.insert(ns_id_lookup_key(&hit.ns_id).into_owned(), r);
                    r
                }
            });
        }
        let (r, created) = match row {
            Some(r) => (r, false),
            None => {
                let measured_at = doc
                    .date
                    .value()
                    .or(doc.date_string.value())
                    .copied()
                    .ok_or(NsEntriesError::MissingDate { doc: index })?;
                let ns_id = NsId::object(doc.id.unwrap_or_else(|| ns_ids.next_object_id()));
                let r = rows.len();
                by_id.insert(ns_id.as_str().to_owned(), r);
                rows.push(RowPlan {
                    target: Target::Insert {
                        id: ids.next_id(),
                        ns_id,
                        measured_at,
                    },
                    core: EntryPatch::default(),
                    ns: NsPatch::default(),
                    validity: Validity::Valid,
                    sys_time: None,
                    type_text: None,
                    extra_docs: Vec::new(),
                    last_doc: index,
                });
                (r, true)
            }
        };
        let plan = &mut rows[r];
        let old_key = plan.key();
        plan.fold(doc, index);
        let new_key = plan.key();
        if old_key != new_key {
            if let Some(old) = old_key
                && let MapEntry::Occupied(e) = by_key.entry(old)
                && *e.get() == r
            {
                e.remove();
            }
            if let Some(new) = new_key {
                by_key.entry(new).or_insert(r);
            }
        }
        slots.push(Slot { row: r, created });
    }
    finish(docs, rows, slots)
}

fn finish(
    docs: &[V1EntryDoc],
    rows: Vec<RowPlan>,
    slots: Vec<Slot>,
) -> Result<WritePlan, NsEntriesError> {
    let mut plan = WritePlan {
        core: Vec::with_capacity(rows.len()),
        ns: Vec::with_capacity(rows.len()),
        ns_ids: Vec::with_capacity(rows.len()),
        extra_merges: Vec::new(),
        slots,
    };
    for row in rows {
        match row.target {
            Target::Insert {
                id,
                ns_id,
                measured_at,
            } => {
                let extra = match row.extra_docs.as_slice() {
                    [] => RowExtra::None,
                    [one] => RowExtra::Doc(*one),
                    many => {
                        let folded = fold_extras(docs, many)?;
                        let checked =
                            Extra::check(folded, "", &mut ExtraBudget::new(&EXTRA_LIMITS))
                                .map_err(|err| NsEntriesError::Extra {
                                    doc: row.last_doc,
                                    err,
                                })?;
                        RowExtra::Folded(checked)
                    }
                };
                plan.core.push(EntryWrite::Insert {
                    id,
                    values: insert_values(row.core, measured_at),
                    validity: row.validity,
                });
                plan.ns_ids.push(ns_id.as_str().to_owned());
                plan.ns.push(NsWrite::Insert {
                    entry_id: id,
                    ns_id,
                    patch: row.ns,
                    extra,
                });
            }
            Target::Stored(hit) => {
                let incoming = match row.extra_docs.as_slice() {
                    [] => None,
                    [one] => {
                        let len = docs
                            .get(*one)
                            .and_then(|d| d.extra.as_text())
                            .map_or(0, str::len);
                        Some((Incoming::Doc(*one), len))
                    }
                    many => {
                        let text = Value::Object(fold_extras(docs, many)?).to_string();
                        let len = text.len();
                        Some((Incoming::Folded(text), len))
                    }
                };
                if let Some((incoming, incoming_len)) = incoming {
                    plan.extra_merges.push(ExtraMerge {
                        entry_id: hit.entry_id,
                        stored_len: hit.extra_len,
                        incoming,
                        incoming_len,
                        doc: row.last_doc,
                    });
                }
                plan.core.push(EntryWrite::Patch {
                    id: hit.entry_id,
                    patch: row.core,
                    validity: row.validity,
                });
                plan.ns_ids.push(hit.ns_id);
                plan.ns.push(NsWrite::Patch {
                    entry_id: hit.entry_id,
                    patch: row.ns,
                });
            }
        }
    }
    Ok(plan)
}

/// Shallow `$set` of the documents' unknown fields in request order: a later value replaces an earlier one in its
/// position, new keys are appended.
fn fold_extras(
    docs: &[V1EntryDoc],
    indices: &[usize],
) -> Result<Map<String, Value>, NsEntriesError> {
    let mut folded = Map::new();
    for text in indices
        .iter()
        .filter_map(|&i| docs.get(i).and_then(|d| d.extra.as_text()))
    {
        set_keys(&mut folded, text)?;
    }
    Ok(folded)
}

/// Sets the top-level keys of the JSON object `text` in `into`.
pub(crate) fn set_keys(into: &mut Map<String, Value>, text: &str) -> Result<(), NsEntriesError> {
    let map: Map<String, Value> =
        serde_json::from_str(text).map_err(|_| NsEntriesError::ExtraText)?;
    for (key, value) in map {
        into.insert(key, value);
    }
    Ok(())
}

fn insert_values(p: EntryPatch, measured_at: DocInstant) -> EntryValues {
    fn set<T>(c: Change<Option<T>>) -> Option<T> {
        match c {
            Change::Keep => None,
            Change::Set(v) => v,
        }
    }
    EntryValues {
        measured_at: match p.measured_at {
            Change::Set(at) => at,
            Change::Keep => measured_at,
        },
        utc_offset: set(p.utc_offset),
        kind: set(p.kind),
        sgv_mgdl: set(p.sgv_mgdl),
        mbg_mgdl: set(p.mbg_mgdl),
        direction: set(p.direction),
        trend: set(p.trend),
        trend_rate: set(p.trend_rate),
        delta: set(p.delta),
        noise: set(p.noise),
        raw_filtered: set(p.raw_filtered),
        raw_unfiltered: set(p.raw_unfiltered),
        rssi: set(p.rssi),
        device: set(p.device),
        cal_slope: set(p.cal_slope),
        cal_intercept: set(p.cal_intercept),
        cal_scale: set(p.cal_scale),
        is_calibration: set(p.is_calibration),
    }
}
