//! `$set` of incoming unknown fields into stored `extra`, in byte-bounded groups (ADR 0006 §7 memory bound).

use std::collections::HashMap;
use std::ops::Range;

use serde_json::Map;
use t1scout_core::id::CoreId;

use super::NsEntriesError;
use super::doc::V1EntryDoc;
use super::plan::{ExtraMerge, Incoming, set_keys};
use crate::pipeline::extra::{EXTRA_LIMITS, Extra, ExtraBudget};

/// Bytes of one group's stored JSONB plus incoming text. A group's fetched texts and merged results stay below about
/// twice this; a single row larger than this still forms its own group.
pub(crate) const EXTRA_GROUP_BYTES: usize = 16 << 20;

/// Consecutive groups of `merges`, in order, each weighing at most `bound` (`stored_len + incoming_len` per merge)
/// unless it is a single merge.
pub(crate) fn extra_groups(merges: &[ExtraMerge], bound: usize) -> Vec<Range<usize>> {
    let mut groups = Vec::new();
    let (mut start, mut weight) = (0, 0_usize);
    for (i, merge) in merges.iter().enumerate() {
        let w = merge.stored_len.saturating_add(merge.incoming_len);
        if i > start && weight.saturating_add(w) > bound {
            groups.push(start..i);
            (start, weight) = (i, 0);
        }
        weight = weight.saturating_add(w);
    }
    if start < merges.len() {
        groups.push(start..merges.len());
    }
    groups
}

/// Merges one group: the stored map with the incoming top-level keys set (existing keys keep their position and
/// take the new value whole, new keys are appended), then the `extra` caps on the result. Returns `(row, text)`.
pub(crate) fn merge_group(
    docs: &[V1EntryDoc],
    merges: &[ExtraMerge],
    mut stored: HashMap<CoreId, Option<String>>,
) -> Result<Vec<(CoreId, String)>, NsEntriesError> {
    let mut merged = Vec::with_capacity(merges.len());
    for merge in merges {
        let mut map = Map::new();
        if let Some(text) = stored.remove(&merge.entry_id).flatten() {
            set_keys(&mut map, &text)?;
        }
        let incoming = match &merge.incoming {
            Incoming::Doc(i) => docs.get(*i).and_then(|d| d.extra.as_text()),
            Incoming::Folded(text) => Some(text.as_str()),
        };
        if let Some(text) = incoming {
            set_keys(&mut map, text)?;
        }
        let checked =
            Extra::check(map, "", &mut ExtraBudget::new(&EXTRA_LIMITS)).map_err(|err| {
                NsEntriesError::Extra {
                    doc: merge.doc,
                    err,
                }
            })?;
        if let Some(text) = checked.into_text() {
            merged.push((merge.entry_id, text));
        }
    }
    Ok(merged)
}
