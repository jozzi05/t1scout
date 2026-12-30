//! Pure write planning for v1 activity: replace by `_id`, last-wins fold. No I/O.

use std::collections::{HashMap, HashSet};

use t1scout_core::activity::{ActivityValues, ActivityWrite, Validity};
use t1scout_core::id::{CoreId, IdSource};

use super::doc::V1ActivityDoc;
use crate::doc::NsId;
use crate::ids::{NsIdSource, ns_id_lookup_key};

/// One stored `ns_id_match` hit.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub(crate) struct IdHit {
    pub(crate) activity_id: CoreId,
    #[sqlx(rename = "ns_id_match")]
    pub(crate) match_key: String,
}

/// Nightscout companion write of one planned row. Insert vs replace is the matching `core[i]` variant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NsWrite {
    pub(crate) activity_id: CoreId,
    pub(crate) ns_id: NsId,
    /// Index of the posted document that supplies `extra` (the last document that won the row).
    pub(crate) extra_doc: usize,
}

/// Row `i` of the plan is `core[i]` and `ns[i]`.
#[derive(Debug, PartialEq)]
pub(crate) struct WritePlan {
    pub(crate) core: Vec<ActivityWrite>,
    pub(crate) ns: Vec<NsWrite>,
    /// Stored `_id` of each posted document, in request order.
    pub(crate) slots: Vec<String>,
}

/// Distinct posted ObjectId lookup keys, first appearance.
pub(crate) fn distinct_posted_ids(docs: &[V1ActivityDoc]) -> Vec<String> {
    let mut seen = HashSet::new();
    docs.iter()
        .filter_map(|doc| doc.id.map(|id| ns_id_lookup_key(&id.to_hex()).into_owned()))
        .filter(|key| seen.insert(key.clone()))
        .collect()
}

fn values_of(doc: &V1ActivityDoc) -> ActivityValues {
    ActivityValues {
        occurred_at: doc.created_at,
        kind: doc.kind.clone(),
        bpm: doc.bpm,
        steps: doc.steps,
        accuracy: doc.accuracy,
        heartrate: doc.heartrate,
        author: doc.author.clone(),
    }
}

fn validity_of(doc: &V1ActivityDoc) -> Validity {
    if doc.is_valid == Some(false) {
        Validity::Deleted
    } else {
        Validity::Valid
    }
}

fn set_core(write: &mut ActivityWrite, values: ActivityValues, validity: Validity) {
    match write {
        ActivityWrite::Insert {
            values: slot,
            validity: flag,
            ..
        }
        | ActivityWrite::Replace {
            values: slot,
            validity: flag,
            ..
        } => {
            *slot = values;
            *flag = validity;
        }
    }
}

/// Walks `docs` in request order. A posted `_id` replaces a stored or already-planned row with the same
/// `ns_id_match`; otherwise it inserts. An absent `_id` always inserts with a new ObjectId. The last
/// document for a match key wins the stored columns. One slot per input document, request order.
pub(crate) fn plan_v1(
    docs: &[V1ActivityDoc],
    hits: Vec<IdHit>,
    ids: &IdSource,
    ns_ids: &NsIdSource,
) -> WritePlan {
    let stored: HashMap<String, CoreId> = hits
        .into_iter()
        .map(|hit| (hit.match_key, hit.activity_id))
        .collect();
    let mut planned: HashMap<String, usize> = HashMap::new();
    let mut core = Vec::new();
    let mut ns: Vec<NsWrite> = Vec::new();
    let mut slots = Vec::with_capacity(docs.len());

    for (index, doc) in docs.iter().enumerate() {
        let ns_id = match doc.id {
            Some(oid) => NsId::object(oid),
            None => NsId::object(ns_ids.next_object_id()),
        };
        let key = ns_id_lookup_key(ns_id.as_str()).into_owned();
        let values = values_of(doc);
        let validity = validity_of(doc);

        if doc.id.is_some()
            && let Some(&row) = planned.get(&key)
        {
            if let Some(write) = core.get_mut(row) {
                set_core(write, values, validity);
            }
            if let Some(write) = ns.get_mut(row) {
                write.ns_id = ns_id.clone();
                write.extra_doc = index;
            }
            slots.push(ns_id.as_str().to_owned());
            continue;
        }

        let row = core.len();
        if let (Some(_), Some(&activity_id)) = (doc.id, stored.get(&key)) {
            core.push(ActivityWrite::Replace {
                id: activity_id,
                values,
                validity,
            });
            ns.push(NsWrite {
                activity_id,
                ns_id: ns_id.clone(),
                extra_doc: index,
            });
        } else {
            let activity_id = ids.next_id();
            core.push(ActivityWrite::Insert {
                id: activity_id,
                values,
                validity,
            });
            ns.push(NsWrite {
                activity_id,
                ns_id: ns_id.clone(),
                extra_doc: index,
            });
        }
        planned.insert(key, row);
        slots.push(ns_id.as_str().to_owned());
    }

    WritePlan { core, ns, slots }
}
