//! v3 search `sort` / `sort$desc` (v3-search-030). Tie-breakers are not added here: the engine
//! appends the core `id` (v3-search-031 known difference).

use t1scout_core::query::{Column, Dir, FieldMap, SortKey};

use crate::v3::params::V3Params;

use super::error::SearchError;

fn is_truthy(value: &str) -> bool {
    !value.is_empty()
}

/// Both `sort` and `sort$desc` present and truthy → Nightscout's combined-parameter 400.
pub(crate) fn check_combined(params: &V3Params) -> Result<(), SearchError> {
    let mut sort = false;
    let mut desc = false;
    for (key, value) in params.pairs() {
        if key == "sort" && is_truthy(value) {
            sort = true;
        } else if key == "sort$desc" && is_truthy(value) {
            desc = true;
        }
    }
    if sort && desc {
        Err(SearchError::SortCombined)
    } else {
        Ok(())
    }
}

fn requested(params: &V3Params) -> Result<Option<(&str, Dir)>, SearchError> {
    let mut asc: Option<&str> = None;
    let mut desc: Option<&str> = None;
    let mut asc_n = 0_usize;
    let mut desc_n = 0_usize;
    for (key, value) in params.pairs() {
        if key == "sort" {
            asc_n = asc_n.saturating_add(1);
            if asc_n > 1 {
                return Err(SearchError::Duplicate);
            }
            if is_truthy(value) {
                asc = Some(value.as_str());
            }
        } else if key == "sort$desc" {
            desc_n = desc_n.saturating_add(1);
            if desc_n > 1 {
                return Err(SearchError::Duplicate);
            }
            if is_truthy(value) {
                desc = Some(value.as_str());
            }
        }
    }
    Ok(match (asc, desc) {
        (Some(field), None) => Some((field, Dir::Asc)),
        (None, Some(field)) => Some((field, Dir::Desc)),
        (None, None) => None,
        (Some(_), Some(_)) => return Err(SearchError::SortCombined),
    })
}

/// Build sort keys after [`check_combined`]. Empty `sort=` / `sort$desc=` are ignored.
pub(crate) fn build<C: Column>(
    params: &V3Params,
    fields: &FieldMap<C>,
) -> Result<Vec<SortKey<C>>, SearchError> {
    let Some((name, dir)) = requested(params)? else {
        return Ok(Vec::new());
    };
    let col = fields.get(name)?;
    Ok(vec![SortKey { col, dir }])
}
