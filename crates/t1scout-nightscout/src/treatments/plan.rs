//! Pure write planning for v1 treatments: rules 1/2/P/3/4 and in-request folding. No I/O: the store passes
//! in the lookup results.
//!
//! Documents are walked in request order. A match takes the smallest core id among every current candidate,
//! planned earlier in this request or stored. A stored row a document touches is taken out of the stored
//! candidate sets; later documents see only its planned state. Fallback candidates are indexed so a same-key
//! batch stays linear in the number of documents and stored hits.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

#[cfg(test)]
use std::cell::Cell;

use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::number::FiniteF64;
use t1scout_core::text::BoundedText;
use t1scout_core::time::DocInstant;
use t1scout_core::treatments::{KeyHit, TreatmentValues, TreatmentWrite, Validity};

use super::NsTreatmentsError;
use super::doc::{Dedup, Rule, V1TreatmentDoc};
use super::sql::IdentifyingRow;
use crate::doc::{NsId, Sent};
use crate::ids::{NsIdSource, ns_id_lookup_key};

/// First row in `{_id:-1}` order among identifier-less candidates. Empty → `None`.
/// `{identifier:-1, _id:-1}` is `id_kind ASC`, then `ns_id DESC`.
pub(super) fn winner(rows: Vec<IdentifyingRow>) -> Option<IdentifyingRow> {
    rows.into_iter().max_by(|a, b| {
        a.ns_id
            .id_kind()
            .cmp(&b.ns_id.id_kind())
            .reverse()
            .then_with(|| a.ns_id.as_str().cmp(b.ns_id.as_str()))
    })
}

/// One identifier-lookup hit. `UNION ALL` may return the same `(ident, treatment_id)` twice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IdentHit {
    pub(crate) ident_index: usize,
    pub(crate) treatment_id: CoreId,
    pub(crate) ns_id: String,
    pub(crate) id_kind: i64,
    pub(crate) identifier: Option<String>,
}

/// One ObjectId-lookup hit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ObjectHit {
    pub(crate) treatment_id: CoreId,
    pub(crate) ns_id: String,
    pub(crate) id_kind: i64,
    pub(crate) identifier: Option<String>,
}

/// Nightscout columns of one fallback-key hit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeyNs {
    pub(crate) treatment_id: CoreId,
    pub(crate) ns_id: String,
    pub(crate) id_kind: i64,
    pub(crate) identifier: Option<String>,
    pub(crate) sync_identifier: Option<String>,
    pub(crate) client_id: Option<String>,
    pub(crate) client_uuid: Option<String>,
    pub(crate) nsclient_id: Option<String>,
    pub(crate) client_ids_numeric: i64,
}

/// Distinct fallback key of a P/3/4 document, owned so the store can pass it to `find_keys`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct OwnedKey {
    pub(crate) occurred_at: DocInstant,
    pub(crate) event_type: Option<String>,
}

/// Nightscout columns of one planned row, excluding `ns_id` / `id_kind` / `extra`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NsColumns {
    pub(crate) identifier: Option<String>,
    pub(crate) subject: Option<BoundedText<256>>,
    pub(crate) modified_by: Option<BoundedText<256>>,
    pub(crate) app: Option<BoundedText<1024>>,
    pub(crate) is_read_only: Option<bool>,
    pub(crate) read_only: Option<bool>,
    pub(crate) readonly: Option<bool>,
    pub(crate) sync_identifier: Option<BoundedText<1024>>,
    pub(crate) client_id: Option<BoundedText<1024>>,
    pub(crate) client_uuid: Option<BoundedText<1024>>,
    pub(crate) nsclient_id: Option<BoundedText<1024>>,
    pub(crate) pump_id: Option<i64>,
    pub(crate) pump_serial: Option<BoundedText<1024>>,
    pub(crate) pump_type: Option<BoundedText<1024>>,
    pub(crate) profile_plugin: Option<BoundedText<1024>>,
    pub(crate) is_announcement: Option<bool>,
    pub(crate) date_at: Option<t1scout_core::time::DocInstant>,
    pub(crate) units_text: Option<BoundedText<1024>>,
    pub(crate) pre_bolus_min: Option<t1scout_core::number::FiniteF64>,
}

/// The `extra` of a written row: bound from the last document folded into it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowExtra {
    Doc(usize),
}

#[derive(Debug, PartialEq)]
pub(crate) enum NsWrite {
    Insert {
        treatment_id: CoreId,
        ns_id: NsId,
        columns: NsColumns,
        extra: RowExtra,
    },
    Replace {
        treatment_id: CoreId,
        ns_id: NsId,
        columns: NsColumns,
        extra: RowExtra,
    },
}

/// Where a posted document went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Slot {
    pub(crate) row: usize,
    pub(crate) created: bool,
    pub(crate) rule: Rule,
    pub(crate) ns_id: String,
    pub(crate) identifier: Option<String>,
}

/// Row `i` of the plan is `core[i]` and `ns[i]`.
#[derive(Debug, PartialEq)]
pub(crate) struct WritePlan {
    pub(crate) core: Vec<TreatmentWrite>,
    pub(crate) ns: Vec<NsWrite>,
    /// One per posted document, in request order.
    pub(crate) slots: Vec<Slot>,
}

#[derive(Clone)]
struct StoredRow {
    ns_id: NsId,
    identifier: Option<String>,
}

#[derive(Clone)]
struct FallbackRow {
    key: OwnedKey,
    identifier: Option<Rc<str>>,
    sync_identifier: Option<Rc<str>>,
    client_id: Option<Rc<str>>,
    client_uuid: Option<Rc<str>>,
    nsclient_id: Option<Rc<str>>,
    client_ids_numeric: i64,
    carbs: Option<u64>,
    insulin: Option<u64>,
}

struct RowPlan {
    id: CoreId,
    insert: bool,
    ns_id: NsId,
    /// `ns_id_lookup_key` of `ns_id`, computed once when the id is set.
    match_key: String,
    identifier: Option<String>,
    values: TreatmentValues,
    columns: NsColumns,
    validity: Validity,
    last_doc: usize,
    /// `None` until the first `apply_doc`. Rule 1/2 stored rows have no fallback hit.
    fallback: Option<FallbackRow>,
    indexed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Target {
    Planned(usize),
    Stored(CoreId),
}

type CandidateSet = BTreeSet<(CoreId, Target)>;

/// `(mask of present text ids, values of the fields in mask)`.
type ClientSubset = (u8, [Option<Rc<str>>; 4]);

#[derive(Default)]
struct FallbackIndex {
    by_prebolus: HashMap<OwnedKey, CandidateSet>,
    by_client: HashMap<OwnedKey, HashMap<ClientSubset, CandidateSet>>,
    by_amounts: HashMap<(OwnedKey, Option<u64>, Option<u64>), CandidateSet>,
}

#[derive(Default)]
struct Planned {
    by_match: HashMap<String, usize>,
    by_ident: HashMap<String, Vec<usize>>,
    fallback: FallbackIndex,
}

#[cfg(test)]
thread_local! {
    static RULE3_LOOKUPS: Cell<u64> = const { Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn reset_rule3_lookups() {
    RULE3_LOOKUPS.with(|count| count.set(0));
}

#[cfg(test)]
pub(crate) fn rule3_lookups() -> u64 {
    RULE3_LOOKUPS.with(Cell::get)
}

#[cfg(test)]
fn note_rule3_lookup() {
    RULE3_LOOKUPS.with(|count| count.set(count.get().saturating_add(1)));
}

fn client_bit(field: u8) -> i64 {
    match field {
        0 => 1,
        1 => 2,
        2 => 4,
        _ => 8,
    }
}

/// Distinct non-empty rule-1 identifiers, in first-appearance order. `""` is not a key.
pub(crate) fn distinct_rule1_identifiers(docs: &[V1TreatmentDoc]) -> Vec<&str> {
    let mut seen = HashSet::new();
    docs.iter()
        .filter_map(rule1_identifier)
        .filter(|ident| seen.insert(*ident))
        .collect()
}

/// Distinct rule-2 ObjectIds as lowercase hex, in first-appearance order.
pub(crate) fn distinct_rule2_ids(docs: &[V1TreatmentDoc]) -> Vec<String> {
    let mut seen = HashSet::new();
    docs.iter()
        .filter_map(rule2_object_id)
        .map(|id| id.to_hex())
        .filter(|hex| seen.insert(hex.clone()))
        .collect()
}

/// Distinct fallback keys of P/3/4 documents, in first-appearance order.
pub(crate) fn distinct_fallback_keys(docs: &[V1TreatmentDoc]) -> Vec<OwnedKey> {
    let mut seen = HashSet::new();
    let mut keys = Vec::new();
    for doc in docs {
        if !uses_fallback(doc) {
            continue;
        }
        let key = doc_key(doc);
        if seen.insert(key.clone()) {
            keys.push(key);
        }
    }
    keys
}

pub(crate) fn rule1_identifier(doc: &V1TreatmentDoc) -> Option<&str> {
    if doc.dedup == Dedup::PreBolusCompanion {
        return None;
    }
    doc.identifier
        .value()
        .map(BoundedText::as_str)
        .filter(|s| !s.is_empty())
}

fn rule2_object_id(doc: &V1TreatmentDoc) -> Option<bson::oid::ObjectId> {
    if doc.dedup == Dedup::PreBolusCompanion || rule1_identifier(doc).is_some() {
        None
    } else {
        doc.id
    }
}

fn uses_fallback(doc: &V1TreatmentDoc) -> bool {
    doc.dedup == Dedup::PreBolusCompanion
        || (rule1_identifier(doc).is_none() && rule2_object_id(doc).is_none())
}

fn sent_text<const MAX: usize>(sent: &Sent<BoundedText<MAX>>) -> Option<BoundedText<MAX>> {
    sent.value().cloned()
}

fn sent_copy<T: Copy>(sent: &Sent<T>) -> Option<T> {
    sent.value().copied()
}

fn event_type_of(doc: &V1TreatmentDoc) -> Option<String> {
    match &doc.event_type {
        Sent::Value(v) => Some(v.as_str().to_owned()),
        Sent::Absent | Sent::Null => None,
    }
}

fn doc_key(doc: &V1TreatmentDoc) -> OwnedKey {
    OwnedKey {
        occurred_at: doc.created_at,
        event_type: event_type_of(doc),
    }
}

fn amount_bits(value: Option<FiniteF64>) -> Option<u64> {
    value.map(|n| n.get().to_bits())
}

fn present_request_id(sent: &Sent<BoundedText<1024>>) -> Option<&str> {
    sent.value()
        .map(BoundedText::as_str)
        .filter(|s| !s.is_empty())
}

fn request_client_ids(doc: &V1TreatmentDoc) -> [Option<&str>; 4] {
    [
        present_request_id(&doc.sync_identifier),
        present_request_id(&doc.client_id),
        present_request_id(&doc.uuid),
        present_request_id(&doc.nsclient_id),
    ]
}

fn any_request_client_id(doc: &V1TreatmentDoc) -> bool {
    request_client_ids(doc).iter().any(Option::is_some)
}

fn rc_text(value: Option<&str>) -> Option<Rc<str>> {
    value.map(Rc::from)
}

fn stored_id_rc(row: &FallbackRow, field: u8) -> Option<&Rc<str>> {
    match field {
        0 => row.sync_identifier.as_ref(),
        1 => row.client_id.as_ref(),
        2 => row.client_uuid.as_ref(),
        _ => row.nsclient_id.as_ref(),
    }
}

fn stored_id_text(row: &FallbackRow, field: u8) -> Option<&str> {
    stored_id_rc(row, field).map(AsRef::as_ref)
}

fn stored_id_present(row: &FallbackRow, field: u8) -> bool {
    let bit = client_bit(field);
    (row.client_ids_numeric & bit) != 0 || stored_id_text(row, field).is_some_and(|s| !s.is_empty())
}

fn identifier_empty(identifier: Option<&str>) -> bool {
    identifier.is_none_or(str::is_empty)
}

fn rule4_eligible(row: &FallbackRow) -> bool {
    identifier_empty(row.identifier.as_deref())
        && (0u8..4).all(|field| !stored_id_present(row, field))
}

fn fallback_from_doc(
    doc: &V1TreatmentDoc,
    identifier: Option<String>,
    numeric: i64,
) -> FallbackRow {
    FallbackRow {
        key: doc_key(doc),
        identifier: rc_text(identifier.as_deref()),
        sync_identifier: rc_text(
            sent_text(&doc.sync_identifier)
                .as_ref()
                .map(BoundedText::as_str),
        ),
        client_id: rc_text(sent_text(&doc.client_id).as_ref().map(BoundedText::as_str)),
        client_uuid: rc_text(sent_text(&doc.uuid).as_ref().map(BoundedText::as_str)),
        nsclient_id: rc_text(
            sent_text(&doc.nsclient_id)
                .as_ref()
                .map(BoundedText::as_str),
        ),
        client_ids_numeric: numeric,
        carbs: amount_bits(doc.carbs),
        insulin: amount_bits(doc.insulin),
    }
}

fn fallback_changed(before: &FallbackRow, after: &FallbackRow) -> bool {
    before.key != after.key
        || before.identifier != after.identifier
        || before.sync_identifier != after.sync_identifier
        || before.client_id != after.client_id
        || before.client_uuid != after.client_uuid
        || before.nsclient_id != after.nsclient_id
        || before.client_ids_numeric != after.client_ids_numeric
        || before.carbs != after.carbs
        || before.insulin != after.insulin
}

fn core_values(doc: &V1TreatmentDoc) -> TreatmentValues {
    TreatmentValues {
        occurred_at: doc.created_at,
        utc_offset: doc.utc_offset,
        event_type: sent_text(&doc.event_type),
        insulin: doc.insulin,
        carbs: doc.carbs,
        fat: sent_copy(&doc.fat),
        protein: sent_copy(&doc.protein),
        duration_min: doc.duration,
        rate: sent_copy(&doc.rate),
        percent: doc.percent,
        absolute: doc.absolute,
        relative: doc.relative,
        notes: doc.notes.clone(),
        author: sent_text(&doc.entered_by),
        glucose: doc.glucose,
        glucose_source: sent_text(&doc.glucose_type),
        targets: doc.targets,
        profile_name: sent_text(&doc.profile),
    }
}

fn ns_columns(doc: &V1TreatmentDoc, identifier: Option<String>) -> NsColumns {
    NsColumns {
        identifier,
        subject: sent_text(&doc.subject),
        modified_by: sent_text(&doc.modified_by),
        app: sent_text(&doc.app),
        is_read_only: sent_copy(&doc.is_read_only),
        read_only: sent_copy(&doc.read_only),
        readonly: sent_copy(&doc.readonly),
        sync_identifier: sent_text(&doc.sync_identifier),
        client_id: sent_text(&doc.client_id),
        client_uuid: sent_text(&doc.uuid),
        nsclient_id: sent_text(&doc.nsclient_id),
        pump_id: sent_copy(&doc.pump_id),
        pump_serial: sent_text(&doc.pump_serial),
        pump_type: sent_text(&doc.pump_type),
        profile_plugin: sent_text(&doc.profile_plugin),
        is_announcement: sent_copy(&doc.is_announcement),
        date_at: sent_copy(&doc.date),
        units_text: sent_text(&doc.units),
        pre_bolus_min: doc.pre_bolus,
    }
}

fn carried_identifier(doc: &V1TreatmentDoc, planned: Option<&str>) -> Option<String> {
    match &doc.identifier {
        Sent::Value(v) => Some(v.as_str().to_owned()),
        Sent::Absent | Sent::Null => planned.map(str::to_owned),
    }
}

fn validity(doc: &V1TreatmentDoc) -> Validity {
    if doc.is_valid == Sent::Value(false) {
        Validity::Deleted
    } else {
        Validity::Valid
    }
}

fn decode_stored(ns_id: String, id_kind: i64) -> Result<NsId, NsTreatmentsError> {
    NsId::stored(ns_id, id_kind)
        .map_err(|err| NsTreatmentsError::Db(sqlx::Error::Decode(Box::new(err))))
}

fn match_key(ns_id: &NsId) -> String {
    ns_id_lookup_key(ns_id.as_str()).into_owned()
}

fn ident_keys(row: &RowPlan) -> impl Iterator<Item = &str> {
    let identifier = row.identifier.as_deref().filter(|ident| !ident.is_empty());
    let legacy = (row.ns_id.id_kind() == 1).then_some(row.ns_id.as_str());
    identifier
        .into_iter()
        .chain(legacy.filter(|ns_id| identifier != Some(*ns_id)))
}

fn add_planned_ident(map: &mut HashMap<String, Vec<usize>>, key: &str, row: usize) {
    let list = map.entry(key.to_owned()).or_default();
    if !list.contains(&row) {
        list.push(row);
    }
}

fn remove_planned_ident(map: &mut HashMap<String, Vec<usize>>, key: &str, row: usize) {
    if let Some(list) = map.get_mut(key) {
        list.retain(|&i| i != row);
        if list.is_empty() {
            map.remove(key);
        }
    }
}

impl Planned {
    fn index(&mut self, row_i: usize, row: &RowPlan, reindex_fallback: bool) {
        self.by_match.insert(row.match_key.clone(), row_i);
        for key in ident_keys(row) {
            add_planned_ident(&mut self.by_ident, key, row_i);
        }
        if reindex_fallback && let Some(fallback) = &row.fallback {
            index_fallback(&mut self.fallback, fallback, row.id, Target::Planned(row_i));
        }
    }

    fn unindex(&mut self, row_i: usize, row: &RowPlan, unindex_fallback_row: bool) {
        self.by_match.remove(&row.match_key);
        for key in ident_keys(row) {
            remove_planned_ident(&mut self.by_ident, key, row_i);
        }
        if unindex_fallback_row && let Some(fallback) = &row.fallback {
            unindex_fallback(&mut self.fallback, fallback, row.id, Target::Planned(row_i));
        }
    }
}

fn add_set<K: Eq + std::hash::Hash>(
    map: &mut HashMap<K, BTreeSet<(CoreId, Target)>>,
    key: K,
    id: CoreId,
    target: Target,
) {
    map.entry(key).or_default().insert((id, target));
}

fn remove_set<K: Eq + std::hash::Hash>(
    map: &mut HashMap<K, BTreeSet<(CoreId, Target)>>,
    key: &K,
    id: CoreId,
    target: Target,
) {
    if let Some(set) = map.get_mut(key) {
        set.remove(&(id, target));
        if set.is_empty() {
            map.remove(key);
        }
    }
}

fn present_text_mask(row: &FallbackRow) -> u8 {
    let mut mask = 0u8;
    for field in 0u8..4 {
        let bit = client_bit(field);
        if (row.client_ids_numeric & bit) == 0
            && stored_id_text(row, field).is_some_and(|s| !s.is_empty())
        {
            mask |= 1u8 << field;
        }
    }
    mask
}

fn client_values(row: &FallbackRow, mask: u8) -> [Option<Rc<str>>; 4] {
    std::array::from_fn(|i| {
        let field = u8::try_from(i).ok()?;
        if mask & (1u8 << field) == 0 {
            None
        } else {
            stored_id_rc(row, field).cloned()
        }
    })
}

fn request_client_subset(doc: &V1TreatmentDoc) -> Option<ClientSubset> {
    let ids = request_client_ids(doc);
    let mut mask = 0u8;
    let values = ids.map(|value| value.map(Rc::from));
    for (i, value) in ids.iter().enumerate() {
        if value.is_some()
            && let Ok(field) = u8::try_from(i)
        {
            mask |= 1u8 << field;
        }
    }
    (mask != 0).then_some((mask, values))
}

fn for_each_client_subset(row: &FallbackRow, mut visit: impl FnMut(ClientSubset)) {
    let present = present_text_mask(row);
    let mut subset = present;
    while subset != 0 {
        visit((subset, client_values(row, subset)));
        subset = (subset - 1) & present;
    }
}

fn add_client(
    index: &mut FallbackIndex,
    key: &OwnedKey,
    subset: ClientSubset,
    id: CoreId,
    target: Target,
) {
    add_set(
        index.by_client.entry(key.clone()).or_default(),
        subset,
        id,
        target,
    );
}

fn remove_client(
    index: &mut FallbackIndex,
    key: &OwnedKey,
    subset: &ClientSubset,
    id: CoreId,
    target: Target,
) {
    if let Some(inner) = index.by_client.get_mut(key) {
        remove_set(inner, subset, id, target);
        if inner.is_empty() {
            index.by_client.remove(key);
        }
    }
}

fn index_fallback(index: &mut FallbackIndex, row: &FallbackRow, id: CoreId, target: Target) {
    add_set(&mut index.by_prebolus, row.key.clone(), id, target);
    for_each_client_subset(row, |subset| {
        add_client(index, &row.key, subset, id, target);
    });
    if rule4_eligible(row) {
        add_set(
            &mut index.by_amounts,
            (row.key.clone(), row.carbs, row.insulin),
            id,
            target,
        );
    }
}

fn unindex_fallback(index: &mut FallbackIndex, row: &FallbackRow, id: CoreId, target: Target) {
    remove_set(&mut index.by_prebolus, &row.key, id, target);
    for_each_client_subset(row, |subset| {
        remove_client(index, &row.key, &subset, id, target);
    });
    if rule4_eligible(row) {
        remove_set(
            &mut index.by_amounts,
            &(row.key.clone(), row.carbs, row.insulin),
            id,
            target,
        );
    }
}

fn fallback_row_of<'a>(
    rows: &'a [RowPlan],
    stored: &'a HashMap<CoreId, FallbackRow>,
    claimed: &HashSet<CoreId>,
    target: Target,
) -> Option<&'a FallbackRow> {
    match target {
        Target::Planned(i) => rows.get(i).and_then(|row| row.fallback.as_ref()),
        Target::Stored(id) => {
            if claimed.contains(&id) {
                None
            } else {
                stored.get(&id)
            }
        }
    }
}

fn pick_first(
    set: Option<&CandidateSet>,
    rows: &[RowPlan],
    stored: &HashMap<CoreId, FallbackRow>,
    claimed: &HashSet<CoreId>,
) -> Option<(CoreId, Target)> {
    let &(id, target) = set?.first()?;
    fallback_row_of(rows, stored, claimed, target)?;
    Some((id, target))
}

fn pick_prebolus(
    index: &FallbackIndex,
    rows: &[RowPlan],
    stored: &HashMap<CoreId, FallbackRow>,
    claimed: &HashSet<CoreId>,
    key: &OwnedKey,
) -> Option<(CoreId, Target)> {
    pick_first(index.by_prebolus.get(key), rows, stored, claimed)
}

fn pick_client_ids(
    index: &FallbackIndex,
    rows: &[RowPlan],
    stored: &HashMap<CoreId, FallbackRow>,
    claimed: &HashSet<CoreId>,
    doc: &V1TreatmentDoc,
    key: &OwnedKey,
) -> Option<(CoreId, Target)> {
    let lookup = request_client_subset(doc)?;
    #[cfg(test)]
    note_rule3_lookup();
    pick_first(
        index
            .by_client
            .get(key)
            .and_then(|inner| inner.get(&lookup)),
        rows,
        stored,
        claimed,
    )
}

fn pick_amounts(
    index: &FallbackIndex,
    rows: &[RowPlan],
    stored: &HashMap<CoreId, FallbackRow>,
    claimed: &HashSet<CoreId>,
    doc: &V1TreatmentDoc,
    key: &OwnedKey,
) -> Option<(CoreId, Target)> {
    pick_first(
        index.by_amounts.get(&(
            key.clone(),
            amount_bits(doc.carbs),
            amount_bits(doc.insulin),
        )),
        rows,
        stored,
        claimed,
    )
}

fn better_fallback(
    planned: Option<(CoreId, Target)>,
    stored: Option<(CoreId, Target)>,
) -> Option<Target> {
    match (planned, stored) {
        (Some(a), Some(b)) => Some(if a.0 <= b.0 { a.1 } else { b.1 }),
        (Some(a), None) => Some(a.1),
        (None, Some(b)) => Some(b.1),
        (None, None) => None,
    }
}

fn select_rule(doc: &V1TreatmentDoc) -> Result<Rule, NsTreatmentsError> {
    if doc.dedup == Dedup::PreBolusCompanion {
        if matches!(doc.identifier, Sent::Value(_)) || doc.id.is_some() {
            return Err(NsTreatmentsError::Internal);
        }
        return Ok(Rule::PreBolus);
    }
    if rule1_identifier(doc).is_some() {
        Ok(Rule::Identifier)
    } else if rule2_object_id(doc).is_some() {
        Ok(Rule::ObjectId)
    } else if any_request_client_id(doc) {
        Ok(Rule::ClientIds)
    } else {
        Ok(Rule::Amounts)
    }
}

/// Plans one v1 write. Identifier hits may repeat a row; they are deduped by `(ident, treatment_id)`.
pub(crate) fn plan_v1(
    docs: &[V1TreatmentDoc],
    ident_hits: Vec<IdentHit>,
    object_hits: Vec<ObjectHit>,
    key_hits: Vec<KeyHit>,
    key_ns: Vec<KeyNs>,
    ids: &IdSource,
    ns_ids: &NsIdSource,
) -> Result<WritePlan, NsTreatmentsError> {
    let idents = distinct_rule1_identifiers(docs);
    let fallback_keys = distinct_fallback_keys(docs);
    let mut stored: HashMap<CoreId, StoredRow> = HashMap::new();
    let mut stored_by_ident: HashMap<String, Vec<CoreId>> = HashMap::new();
    let mut stored_by_match: HashMap<String, CoreId> = HashMap::new();
    let mut seen_ident_hit: HashSet<(usize, CoreId)> = HashSet::new();

    for hit in ident_hits {
        if !seen_ident_hit.insert((hit.ident_index, hit.treatment_id)) {
            continue;
        }
        let ns_id = decode_stored(hit.ns_id, hit.id_kind)?;
        stored.entry(hit.treatment_id).or_insert_with(|| StoredRow {
            ns_id: ns_id.clone(),
            identifier: hit.identifier.clone(),
        });
        if let Some(ident) = idents.get(hit.ident_index) {
            stored_by_ident
                .entry((*ident).to_owned())
                .or_default()
                .push(hit.treatment_id);
        }
        stored_by_match.insert(match_key(&ns_id), hit.treatment_id);
    }
    for ids_for_ident in stored_by_ident.values_mut() {
        ids_for_ident.sort();
        ids_for_ident.dedup();
    }

    for hit in object_hits {
        let ns_id = decode_stored(hit.ns_id, hit.id_kind)?;
        stored.entry(hit.treatment_id).or_insert_with(|| StoredRow {
            ns_id: ns_id.clone(),
            identifier: hit.identifier,
        });
        stored_by_match.insert(match_key(&ns_id), hit.treatment_id);
    }

    let mut ns_by_id: HashMap<CoreId, KeyNs> = HashMap::new();
    for row in key_ns {
        ns_by_id.insert(row.treatment_id, row);
    }
    let mut stored_fallback: HashMap<CoreId, FallbackRow> = HashMap::new();
    let mut stored_index = FallbackIndex::default();
    for hit in key_hits {
        let key = fallback_keys
            .get(hit.key)
            .cloned()
            .ok_or(NsTreatmentsError::Internal)?;
        let ns = ns_by_id
            .get(&hit.id)
            .ok_or(NsTreatmentsError::MissingNsRow)?;
        let ns_id = decode_stored(ns.ns_id.clone(), ns.id_kind)?;
        stored.entry(hit.id).or_insert_with(|| StoredRow {
            ns_id: ns_id.clone(),
            identifier: ns.identifier.clone(),
        });
        let fallback = FallbackRow {
            key,
            identifier: rc_text(ns.identifier.as_deref()),
            sync_identifier: rc_text(ns.sync_identifier.as_deref()),
            client_id: rc_text(ns.client_id.as_deref()),
            client_uuid: rc_text(ns.client_uuid.as_deref()),
            nsclient_id: rc_text(ns.nsclient_id.as_deref()),
            client_ids_numeric: ns.client_ids_numeric,
            carbs: amount_bits(hit.carbs),
            insulin: amount_bits(hit.insulin),
        };
        if stored_fallback.insert(hit.id, fallback.clone()).is_none() {
            index_fallback(&mut stored_index, &fallback, hit.id, Target::Stored(hit.id));
        }
    }

    let mut rows: Vec<RowPlan> = Vec::new();
    let mut claimed: HashSet<CoreId> = HashSet::new();
    let mut planned = Planned::default();
    let mut slots = Vec::with_capacity(docs.len());

    for (index, doc) in docs.iter().enumerate() {
        let rule = select_rule(doc)?;
        let key = doc_key(doc);
        let target = match rule {
            Rule::Identifier => {
                let ident = rule1_identifier(doc).ok_or(NsTreatmentsError::Internal)?;
                pick_identifier(&rows, &planned.by_ident, &stored_by_ident, &claimed, ident)
            }
            Rule::ObjectId => {
                let oid = rule2_object_id(doc).ok_or(NsTreatmentsError::Internal)?;
                pick_object(&planned.by_match, &stored_by_match, &claimed, &oid.to_hex())
            }
            Rule::PreBolus => better_fallback(
                pick_prebolus(&planned.fallback, &rows, &stored_fallback, &claimed, &key),
                pick_prebolus(&stored_index, &rows, &stored_fallback, &claimed, &key),
            ),
            Rule::ClientIds => better_fallback(
                pick_client_ids(
                    &planned.fallback,
                    &rows,
                    &stored_fallback,
                    &claimed,
                    doc,
                    &key,
                ),
                pick_client_ids(&stored_index, &rows, &stored_fallback, &claimed, doc, &key),
            ),
            Rule::Amounts => better_fallback(
                pick_amounts(
                    &planned.fallback,
                    &rows,
                    &stored_fallback,
                    &claimed,
                    doc,
                    &key,
                ),
                pick_amounts(&stored_index, &rows, &stored_fallback, &claimed, doc, &key),
            ),
        };

        let (row_i, created) = match target {
            Some(Target::Planned(i)) => (i, false),
            Some(Target::Stored(id)) => {
                let stored_row = stored.get(&id).ok_or(NsTreatmentsError::Internal)?;
                let i = rows.len();
                let ns_id = stored_row.ns_id.clone();
                let identifier = stored_row.identifier.clone();
                rows.push(RowPlan {
                    id,
                    insert: false,
                    match_key: match_key(&ns_id),
                    ns_id,
                    identifier: identifier.clone(),
                    values: core_values(doc),
                    columns: ns_columns(doc, identifier),
                    validity: Validity::Valid,
                    last_doc: index,
                    fallback: stored_fallback.get(&id).cloned(),
                    indexed: false,
                });
                claimed.insert(id);
                if let Some(stored_fb) = stored_fallback.get(&id) {
                    unindex_fallback(&mut stored_index, stored_fb, id, Target::Stored(id));
                }
                (i, false)
            }
            None => {
                let ns_id = match rule {
                    Rule::ObjectId => {
                        let oid = doc.id.ok_or(NsTreatmentsError::Internal)?;
                        NsId::object(oid)
                    }
                    Rule::Identifier | Rule::PreBolus | Rule::ClientIds | Rule::Amounts => {
                        NsId::object(ns_ids.next_object_id())
                    }
                };
                let i = rows.len();
                let id = ids.next_id();
                rows.push(RowPlan {
                    id,
                    insert: true,
                    match_key: match_key(&ns_id),
                    ns_id,
                    identifier: None,
                    values: core_values(doc),
                    columns: ns_columns(doc, None),
                    validity: Validity::Valid,
                    last_doc: index,
                    fallback: None,
                    indexed: false,
                });
                (i, true)
            }
        };

        let plan = rows.get_mut(row_i).ok_or(NsTreatmentsError::Internal)?;
        apply_doc(plan, doc, index, rule, row_i, &mut planned);
        slots.push(Slot {
            row: row_i,
            created,
            rule,
            ns_id: plan.ns_id.as_str().to_owned(),
            identifier: plan.identifier.clone(),
        });
    }

    finish(rows, slots)
}

fn pick_identifier(
    rows: &[RowPlan],
    planned_by_ident: &HashMap<String, Vec<usize>>,
    stored_by_ident: &HashMap<String, Vec<CoreId>>,
    claimed: &HashSet<CoreId>,
    ident: &str,
) -> Option<Target> {
    let mut best: Option<(CoreId, Target)> = None;
    if let Some(indices) = planned_by_ident.get(ident) {
        for &i in indices {
            if let Some(row) = rows.get(i) {
                consider(&mut best, row.id, Target::Planned(i));
            }
        }
    }
    if let Some(ids) = stored_by_ident.get(ident) {
        for id in ids {
            if !claimed.contains(id) {
                consider(&mut best, *id, Target::Stored(*id));
            }
        }
    }
    best.map(|(_, target)| target)
}

fn pick_object(
    planned_by_match: &HashMap<String, usize>,
    stored_by_match: &HashMap<String, CoreId>,
    claimed: &HashSet<CoreId>,
    key: &str,
) -> Option<Target> {
    if let Some(&i) = planned_by_match.get(key) {
        return Some(Target::Planned(i));
    }
    stored_by_match.get(key).copied().and_then(|id| {
        if claimed.contains(&id) {
            None
        } else {
            Some(Target::Stored(id))
        }
    })
}

fn consider(best: &mut Option<(CoreId, Target)>, id: CoreId, target: Target) {
    match best {
        Some((current, _)) if *current <= id => {}
        _ => *best = Some((id, target)),
    }
}

fn apply_doc(
    plan: &mut RowPlan,
    doc: &V1TreatmentDoc,
    index: usize,
    rule: Rule,
    row_i: usize,
    planned: &mut Planned,
) {
    let identifier = carried_identifier(doc, plan.identifier.as_deref());
    let next = fallback_from_doc(doc, identifier.clone(), 0);
    let reindex_fallback = match &plan.fallback {
        Some(before) if plan.indexed => fallback_changed(before, &next),
        _ => true,
    };
    if plan.indexed {
        planned.unindex(row_i, plan, reindex_fallback);
    }
    if rule == Rule::ObjectId
        && let Some(oid) = doc.id
    {
        plan.ns_id = NsId::object(oid);
        plan.match_key = match_key(&plan.ns_id);
    }
    plan.identifier = identifier.clone();
    plan.values = core_values(doc);
    plan.columns = ns_columns(doc, identifier);
    plan.validity = validity(doc);
    plan.last_doc = index;
    plan.fallback = Some(next);
    planned.index(row_i, plan, reindex_fallback);
    plan.indexed = true;
}

fn finish(rows: Vec<RowPlan>, slots: Vec<Slot>) -> Result<WritePlan, NsTreatmentsError> {
    let mut plan = WritePlan {
        core: Vec::with_capacity(rows.len()),
        ns: Vec::with_capacity(rows.len()),
        slots,
    };
    for row in rows {
        if row.insert {
            plan.core.push(TreatmentWrite::Insert {
                id: row.id,
                values: row.values,
                validity: row.validity,
            });
            plan.ns.push(NsWrite::Insert {
                treatment_id: row.id,
                ns_id: row.ns_id,
                columns: row.columns,
                extra: RowExtra::Doc(row.last_doc),
            });
        } else {
            plan.core.push(TreatmentWrite::Replace {
                id: row.id,
                values: row.values,
                validity: row.validity,
            });
            plan.ns.push(NsWrite::Replace {
                treatment_id: row.id,
                ns_id: row.ns_id,
                columns: row.columns,
                extra: RowExtra::Doc(row.last_doc),
            });
        }
    }
    Ok(plan)
}

#[cfg(test)]
mod winner_tests {
    use t1scout_core::id::CoreId;

    use super::*;

    fn row(n: u8, ns_id: NsId) -> IdentifyingRow {
        IdentifyingRow {
            treatment_id: CoreId::from_bytes({
                let mut bytes = [0_u8; 16];
                bytes[15] = n;
                bytes
            }),
            ns_id,
            identifier: None,
            date_at: None,
            app: None,
            subject: None,
            modified_by: None,
            is_read_only: None,
            read_only: None,
            readonly: None,
            date: None,
            utc_offset: None,
            event_type: None,
            device: None,
            extra_app: None,
            extra_subject: None,
            extra_modified_by: None,
        }
    }

    fn object(hex: &str) -> NsId {
        NsId::stored(hex.to_owned(), 0).expect("object id")
    }

    fn string(id: &str) -> NsId {
        NsId::stored(id.to_owned(), 1).expect("string id")
    }

    #[test]
    fn winner_prefers_object_id_then_larger_ns_id_empty_is_none() {
        assert!(winner(Vec::new()).is_none());

        let object_id = row(1, object("ffffffffffffffffffffffff"));
        let string_id = row(2, string("000000000000000000000000"));
        let picked = winner(vec![string_id, object_id.clone()]).expect("object first");
        assert_eq!(picked.treatment_id, object_id.treatment_id);

        let smaller = row(3, object("65a4f0000000000000000001"));
        let larger = row(4, object("65a4f0000000000000000002"));
        let picked = winner(vec![smaller, larger.clone()]).expect("larger ns_id");
        assert_eq!(picked.treatment_id, larger.treatment_id);
    }
}
