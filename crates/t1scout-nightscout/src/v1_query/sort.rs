//! v1 `sort`.
//!
//! Entries: only `sort[date]`, with the directions the MongoDB driver Nightscout installs accepts (mongodb 5.9.2
//! `src/sort.ts:35-50`, `String(direction).toLowerCase()`): `1`, `asc`, `ascending` and `-1`, `desc`,
//! `descending`, in any case. Any other key, direction or a second `sort` key → 400 (Nightscout answers 200 for other
//! fields and 500 for other directions; query.md "t1scout query language").
//!
//! `/profiles`: only `sort[startDate]`, read as Nightscout's `query_sort` does (`lib/server/profile.js:179-193`):
//! `== '1'` → ascending, any other value → descending. Any other key or a second `sort` key → 400.

use t1scout_core::query::Dir;

use super::V1Params;
use super::error::ParseError;

/// The `sort` keys of a query string: the first key's field name (`Some(name)` for exactly `sort[name]`, `None` for
/// any other shape), its value, and how many keys there were.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RawSort {
    first: Option<(Option<String>, String)>,
    keys: usize,
}

impl RawSort {
    pub(crate) fn push(&mut self, field: Option<&str>, value: &str) {
        if self.first.is_none() {
            self.first = Some((field.map(str::to_owned), value.to_owned()));
        }
        self.keys = self.keys.saturating_add(1);
    }

    /// The value of the only `sort` key, if it is exactly `sort[field]`; `Ok(None)` without `sort`.
    fn only(&self, field: &str) -> Result<Option<&str>, ()> {
        let Some((name, value)) = &self.first else {
            return Ok(None);
        };
        if self.keys > 1 || name.as_deref() != Some(field) {
            return Err(());
        }
        Ok(Some(value))
    }
}

/// The selection direction of a v1 entries read: newest first unless `sort[date]` asks for ascending.
pub(crate) fn resolve(params: &V1Params) -> Result<Dir, ParseError> {
    let Some(value) = params
        .sort()
        .only("date")
        .map_err(|()| ParseError::BadSort)?
    else {
        return Ok(Dir::Desc);
    };
    // ASCII case folding equals JS `toLowerCase` for these words: no other character lowercases into them.
    let is = |word: &str| value.eq_ignore_ascii_case(word);
    if is("1") || is("asc") || is("ascending") {
        Ok(Dir::Asc)
    } else if is("-1") || is("desc") || is("descending") {
        Ok(Dir::Desc)
    } else {
        Err(ParseError::BadSort)
    }
}

/// The `startDate` direction of a `/profiles` read: ascending only for exactly `sort[startDate]=1`; descending
/// without `sort` and for any other value.
pub(crate) fn resolve_profile(params: &V1Params) -> Result<Dir, ParseError> {
    match params.sort().only("startDate") {
        Ok(Some("1")) => Ok(Dir::Asc),
        Ok(_) => Ok(Dir::Desc),
        Err(()) => Err(ParseError::BadProfileSort),
    }
}
