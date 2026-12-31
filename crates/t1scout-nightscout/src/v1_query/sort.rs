//! v1 entries `sort`: only `sort[date]`, with the directions the MongoDB driver Nightscout installs accepts (mongodb
//! 5.9.2 `src/sort.ts:35-50`, `String(direction).toLowerCase()`): `1`, `asc`, `ascending` and `-1`, `desc`,
//! `descending`, in any case. Any other key, direction or a second `sort` key → 400 (Nightscout answers 200 for other
//! fields and 500 for other directions; query.md "t1scout query language").

use t1scout_core::query::Dir;

use super::V1Params;
use super::error::ParseError;

/// The `sort` keys of a query string: whether the first is exactly `sort[date]`, its value, and how many there were.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RawSort {
    first: Option<(bool, String)>,
    keys: usize,
}

impl RawSort {
    pub(crate) fn push(&mut self, is_date: bool, value: &str) {
        if self.first.is_none() {
            self.first = Some((is_date, value.to_owned()));
        }
        self.keys = self.keys.saturating_add(1);
    }
}

/// The selection direction of a v1 entries read: newest first unless `sort[date]` asks for ascending.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v1 entries reads (#143)")
)]
pub(crate) fn resolve(params: &V1Params) -> Result<Dir, ParseError> {
    let sort = params.sort();
    let Some((is_date, value)) = &sort.first else {
        return Ok(Dir::Desc);
    };
    if sort.keys > 1 || !is_date {
        return Err(ParseError::BadSort);
    }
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
