//! Pure write planning for v1 treatments: rules 1 and 2, insert, and in-request folding. No I/O: the store passes
//! in the lookup results.
//!
//! Documents are walked in request order. A rule-1 match takes the smallest core id among every current candidate,
//! planned earlier in this request or stored. Rows inserted in this request only match when no stored row matches
//! that identifier, because their generated ids are larger. A stored row a document touches is taken out of the
//! stored candidate sets; later documents see only its planned state.

use std::collections::{HashMap, HashSet};

use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::text::BoundedText;
use t1scout_core::treatments::{TreatmentValues, TreatmentWrite, Validity};

use super::NsTreatmentsError;
use super::doc::{Rule, V1TreatmentDoc};
use crate::doc::{NsId, Sent};
use crate::ids::{NsIdSource, ns_id_lookup_key};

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

pub(crate) fn rule1_identifier(doc: &V1TreatmentDoc) -> Option<&str> {
    doc.identifier
        .value()
        .map(BoundedText::as_str)
        .filter(|s| !s.is_empty())
}

fn rule2_object_id(doc: &V1TreatmentDoc) -> Option<bson::oid::ObjectId> {
    if rule1_identifier(doc).is_some() {
        None
    } else {
        doc.id
    }
}

fn sent_text<const MAX: usize>(sent: &Sent<BoundedText<MAX>>) -> Option<BoundedText<MAX>> {
    sent.value().cloned()
}

fn sent_copy<T: Copy>(sent: &Sent<T>) -> Option<T> {
    sent.value().copied()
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

fn index_planned(
    row_i: usize,
    row: &RowPlan,
    planned_by_match: &mut HashMap<String, usize>,
    planned_by_ident: &mut HashMap<String, Vec<usize>>,
) {
    planned_by_match.insert(row.match_key.clone(), row_i);
    for key in ident_keys(row) {
        add_planned_ident(planned_by_ident, key, row_i);
    }
}

fn unindex_planned(
    row_i: usize,
    row: &RowPlan,
    planned_by_match: &mut HashMap<String, usize>,
    planned_by_ident: &mut HashMap<String, Vec<usize>>,
) {
    planned_by_match.remove(&row.match_key);
    for key in ident_keys(row) {
        remove_planned_ident(planned_by_ident, key, row_i);
    }
}

/// Plans one v1 write. Identifier hits may repeat a row; they are deduped by `(ident, treatment_id)`.
pub(crate) fn plan_v1(
    docs: &[V1TreatmentDoc],
    ident_hits: Vec<IdentHit>,
    object_hits: Vec<ObjectHit>,
    ids: &IdSource,
    ns_ids: &NsIdSource,
) -> Result<WritePlan, NsTreatmentsError> {
    let idents = distinct_rule1_identifiers(docs);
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

    let mut rows: Vec<RowPlan> = Vec::new();
    let mut claimed: HashSet<CoreId> = HashSet::new();
    let mut planned_by_match: HashMap<String, usize> = HashMap::new();
    let mut planned_by_ident: HashMap<String, Vec<usize>> = HashMap::new();
    let mut slots = Vec::with_capacity(docs.len());

    for (index, doc) in docs.iter().enumerate() {
        let (rule, target) = if let Some(ident) = rule1_identifier(doc) {
            (
                Rule::Identifier,
                pick_identifier(&rows, &planned_by_ident, &stored_by_ident, &claimed, ident),
            )
        } else if let Some(oid) = rule2_object_id(doc) {
            let key = oid.to_hex();
            (
                Rule::ObjectId,
                pick_object(&planned_by_match, &stored_by_match, &claimed, &key),
            )
        } else {
            (Rule::Insert, None)
        };

        let (row_i, created) = match target {
            Some(Target::Planned(i)) => (i, false),
            Some(Target::Stored(id)) => {
                let stored_row = stored.get(&id).ok_or(NsTreatmentsError::Internal)?;
                let i = rows.len();
                let ns_id = stored_row.ns_id.clone();
                rows.push(RowPlan {
                    id,
                    insert: false,
                    match_key: match_key(&ns_id),
                    ns_id,
                    identifier: stored_row.identifier.clone(),
                    values: core_values(doc),
                    columns: ns_columns(doc, stored_row.identifier.clone()),
                    validity: Validity::Valid,
                    last_doc: index,
                });
                claimed.insert(id);
                (i, false)
            }
            None => {
                let ns_id = match rule {
                    Rule::ObjectId => {
                        let oid = doc.id.ok_or(NsTreatmentsError::Internal)?;
                        NsId::object(oid)
                    }
                    Rule::Identifier | Rule::Insert => NsId::object(ns_ids.next_object_id()),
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
                });
                (i, true)
            }
        };

        let plan = rows.get_mut(row_i).ok_or(NsTreatmentsError::Internal)?;
        apply_doc(
            plan,
            doc,
            index,
            rule,
            row_i,
            &mut planned_by_match,
            &mut planned_by_ident,
        );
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

enum Target {
    Planned(usize),
    Stored(CoreId),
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
    planned_by_match: &mut HashMap<String, usize>,
    planned_by_ident: &mut HashMap<String, Vec<usize>>,
) {
    unindex_planned(row_i, plan, planned_by_match, planned_by_ident);
    let identifier = carried_identifier(doc, plan.identifier.as_deref());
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
    index_planned(row_i, plan, planned_by_match, planned_by_ident);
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
