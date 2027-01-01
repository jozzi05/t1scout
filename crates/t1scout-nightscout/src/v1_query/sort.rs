//! v1 `sort`: only the collection's date field (`sort[date]` for entries, `sort[created_at]` for treatments), with the
//! directions the MongoDB driver Nightscout installs accepts (mongodb 5.9.2 `src/sort.ts:35-50`,
//! `String(direction).toLowerCase()`): `1`, `asc`, `ascending` and `-1`, `desc`, `descending`, in any case. Any other
//! key, direction or a second `sort` key → 400 (Nightscout answers 200 for other fields and 500 for other directions;
//! query.md "t1scout query language").

use t1scout_core::query::Dir;

use super::V1Params;
use super::error::ParseError;

/// The `sort` keys of a query string: the first one's field (`None` unless it is exactly `sort[<field>]`), its value,
/// and how many there were.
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
}

/// The selection direction of a v1 read sorted on `field`: newest first unless `sort[<field>]` asks for ascending.
pub(crate) fn resolve(params: &V1Params, field: &str) -> Result<Dir, ParseError> {
    let sort = params.sort();
    let Some((sorted, value)) = &sort.first else {
        return Ok(Dir::Desc);
    };
    if sort.keys > 1 || sorted.as_deref() != Some(field) {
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
