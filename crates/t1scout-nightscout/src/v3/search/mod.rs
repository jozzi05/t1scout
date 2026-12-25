//! v3 search parser: filters (136.1). Sort, limit, skip and fields are 136.2.
//!
//! Functions are sync. The route (M2-24) runs them in `spawn_blocking` because `Pattern::new`
//! compiles regexes. The parser does not log.

mod coerce;
mod error;
mod filter;

#[cfg(test)]
mod tests;
