//! Compose a v3 search into a [`Query`] plus [`Projection`].
//!
//! Nightscout 400s run first (operators, combined sort, limit, skip), then t1scout-only checks
//! (filter build, sort field, fields). Stops at the first error. Filters are expanded once.

use t1scout_core::query::{Column, FieldMap, Query, Visibility};

use crate::v3::params::{Projection, V3Params};

use super::error::SearchError;
use super::filter;
use super::skip::skip;
use super::sort;

/// Parse sort, limit, skip, filter and fields into a validated query.
pub(crate) fn query<C: Column>(
    params: &V3Params,
    fields: &FieldMap<C>,
) -> Result<(Query<C>, Projection), SearchError> {
    let expanded = filter::prepare(params)?;
    sort::check_combined(params)?;
    let limit = params.limit().map_err(SearchError::from_params)?;
    let skip = skip(params)?;
    let (filter, visibility) = filter::build_from(expanded, fields)?;
    debug_assert_eq!(visibility, Visibility::Live);
    let sort = sort::build(params, fields)?;
    let projection = params.fields().map_err(SearchError::from_params)?;
    let query = Query {
        filter,
        visibility,
        sort,
        limit,
        skip,
    };
    query.validate()?;
    Ok((query, projection))
}
