//! v3 search parser: filters, sort, skip, and the composed [`query`].
//!
//! Functions are sync. The route (M2-24) runs them in `spawn_blocking` because `Pattern::new`
//! compiles regexes. The parser does not log.

mod coerce;
mod error;
mod filter;
mod query;
mod skip;
mod sort;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_query;
