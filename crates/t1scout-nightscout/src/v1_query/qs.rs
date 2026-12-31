//! Build the v1 `find` tree and raw `count` from the flat query-string pairs.

use std::collections::BTreeMap;

use super::error::{CountShape, ParseError};
use super::sort::RawSort;

/// Most `[…]` groups on one key (qs `depth`).
pub(crate) const MAX_KEY_DEPTH: usize = 5;
/// Longest decoded key, in characters.
pub(crate) const MAX_KEY_CHARS: usize = 128;
/// Longest `$…` path segment, in characters.
pub(crate) const MAX_TOKEN_CHARS: usize = 32;
/// Highest list index accepted (`$in` / `$or`). Index 100 is allowed; 101 is not.
pub(crate) const MAX_LIST_INDEX: u32 = 100;

/// One node of the decoded `find` object. Every leaf is a string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RawNode {
    Leaf(String),
    Object(BTreeMap<String, RawNode>),
    List(Vec<RawNode>),
}

impl RawNode {
    pub(crate) fn as_leaf(&self) -> Option<&str> {
        match self {
            Self::Leaf(s) => Some(s),
            Self::Object(_) | Self::List(_) => None,
        }
    }

    pub(crate) fn as_object(&self) -> Option<&BTreeMap<String, RawNode>> {
        match self {
            Self::Object(map) => Some(map),
            Self::Leaf(_) | Self::List(_) => None,
        }
    }

    pub(crate) fn as_list(&self) -> Option<&[RawNode]> {
        match self {
            Self::List(items) => Some(items),
            Self::Leaf(_) | Self::Object(_) => None,
        }
    }

    pub(crate) fn get(&self, key: &str) -> Option<&RawNode> {
        self.as_object().and_then(|map| map.get(key))
    }
}

/// Nested `find` object. Empty when `find` is absent or `find=`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RawFind {
    root: BTreeMap<String, RawNode>,
}

impl RawFind {
    pub(crate) fn empty() -> Self {
        Self {
            root: BTreeMap::new(),
        }
    }

    pub(crate) fn get(&self, field: &str) -> Option<&RawNode> {
        self.root.get(field)
    }

    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "first used by the v1 list routes")
    )]
    pub(crate) fn is_empty(&self) -> bool {
        self.root.is_empty()
    }

    pub(crate) fn contains_key(&self, field: &str) -> bool {
        self.root.contains_key(field)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&str, &RawNode)> {
        self.root.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// Insert or replace a top-level `find` field. Used by `/entries/{type}` and `DELETE …/{id}`.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "first used by `/api/v1/entries/{type}` (#143)")
    )]
    pub(crate) fn set_top(&mut self, field: &str, node: RawNode) {
        self.root.insert(field.to_owned(), node);
    }

    /// Drop a top-level `find` field. Used by `DELETE …/*` to clear an injected `_id`.
    pub(crate) fn remove_top(&mut self, field: &str) {
        self.root.remove(field);
    }
}

#[derive(Debug)]
enum Building {
    Leaf(String),
    Object(BTreeMap<String, Building>),
    Push(Vec<Building>),
    Index(BTreeMap<u32, Building>),
}

enum InsertError {
    Cap(ParseError),
    Shape(ParseError),
}

/// Partial `find` tree (kept for the `count=0` window check), shape error, raw `count`, presence.
pub(crate) struct ParsedPairs {
    pub find: RawFind,
    pub find_error: Option<ParseError>,
    pub count: Result<Option<String>, CountShape>,
    pub find_present: bool,
    pub sort: RawSort,
}

/// Decode `find` and `count` from already-flat pairs. Caps apply only to `find` keys.
/// Bracketed `count[…]` is a count shape error even when a find cap would also fire.
/// `find` shape errors are stored so `/profile` can still read `count`. A bad `count` shape is
/// stored and wins over a later `find` cap.
pub(crate) fn parse_pairs(pairs: &[(String, String)]) -> Result<ParsedPairs, ParseError> {
    let mut find_build = Building::Object(BTreeMap::new());
    let mut find_error: Option<ParseError> = None;
    let mut cap_error: Option<ParseError> = None;
    let mut find_seen = false;
    let mut scalar_seen = false;
    let mut scalar_count: usize = 0;
    let mut bracketed = false;
    let mut find_scalar: Option<String> = None;
    let mut count: Option<String> = None;
    let mut count_shape: Option<CountShape> = None;
    let mut sort = RawSort::default();

    for (key, value) in pairs {
        let Some(segments) = split_key(key) else {
            continue;
        };
        let Some(head) = segments.first().copied() else {
            continue;
        };
        if head == "sort" {
            sort.push(segments.as_slice() == ["sort", "date"], value);
            continue;
        }
        if head != "find" && head != "count" {
            continue;
        }

        match head {
            "count" => {
                if count_shape.is_some() {
                    continue;
                }
                if count.is_some() {
                    count_shape = Some(CountShape::Duplicate);
                } else if segments.len() == 1 {
                    count = Some(value.clone());
                } else {
                    // Bracketed `count[…]` is a bad count shape, even when a find cap would fire.
                    count_shape = Some(CountShape::NotString);
                }
            }
            "find" => {
                if let Err(err) = check_key_caps(key).and_then(|()| {
                    if segments.len().saturating_sub(1) > MAX_KEY_DEPTH {
                        Err(ParseError::KeyTooDeep)
                    } else {
                        check_segment_caps(&segments)
                    }
                }) {
                    if cap_error.is_none() {
                        cap_error = Some(err);
                    }
                    continue;
                }
                find_seen = true;
                if segments.len() == 1 {
                    if scalar_seen || bracketed {
                        find_error = find_error.or(Some(ParseError::FindNotObject));
                    }
                    scalar_seen = true;
                    scalar_count = scalar_count.saturating_add(1);
                    find_scalar = Some(value.clone());
                } else {
                    bracketed = true;
                    if scalar_seen {
                        find_error = find_error.or(Some(ParseError::FindNotObject));
                    }
                    if let Some(path) = segments.get(1..) {
                        match insert(&mut find_build, path, value) {
                            Ok(()) => {}
                            Err(InsertError::Cap(err)) => {
                                if cap_error.is_none() {
                                    cap_error = Some(err);
                                }
                            }
                            Err(InsertError::Shape(err)) => {
                                find_error = find_error.or(Some(err));
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    let find_present = if bracketed || scalar_count >= 2 {
        true
    } else if let Some(s) = &find_scalar {
        !s.is_empty()
    } else {
        find_seen
    };

    if scalar_seen && !bracketed {
        if find_scalar.as_ref().is_some_and(|s| !s.is_empty()) {
            find_error = find_error.or(Some(ParseError::FindNotObject));
        }
    } else if scalar_seen && bracketed {
        find_error = find_error.or(Some(ParseError::FindNotObject));
    }

    let find = match compact(find_build) {
        Ok(RawNode::Object(root)) => RawFind { root },
        Ok(RawNode::Leaf(_) | RawNode::List(_)) => {
            find_error = find_error.or(Some(ParseError::FindNotObject));
            RawFind::empty()
        }
        Err(InsertError::Cap(err)) => {
            if cap_error.is_none() {
                cap_error = Some(err);
            }
            RawFind::empty()
        }
        Err(InsertError::Shape(err)) => {
            find_error = find_error.or(Some(err));
            RawFind::empty()
        }
    };

    let count = match count_shape {
        Some(shape) => Err(shape),
        None => Ok(count),
    };

    if count.is_ok()
        && let Some(err) = cap_error.clone()
    {
        return Err(err);
    }

    Ok(ParsedPairs {
        find,
        find_error: find_error.or(cap_error),
        count,
        find_present,
        sort,
    })
}

fn check_key_caps(key: &str) -> Result<(), ParseError> {
    if key.chars().count() > MAX_KEY_CHARS {
        return Err(ParseError::KeyTooLong);
    }
    Ok(())
}

fn check_segment_caps(segments: &[&str]) -> Result<(), ParseError> {
    for (i, seg) in segments.iter().enumerate() {
        if i == 0 {
            continue;
        }
        if seg.starts_with('$') && seg.chars().count() > MAX_TOKEN_CHARS {
            return Err(ParseError::TokenTooLong);
        }
        if digit_index_too_large(seg) {
            return Err(ParseError::IndexTooLarge);
        }
    }
    Ok(())
}

fn digit_index_too_large(seg: &str) -> bool {
    if seg.is_empty() || !seg.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    if seg.len() > 1 && seg.starts_with('0') {
        return false;
    }
    match seg.parse::<u32>() {
        Ok(index) => index > MAX_LIST_INDEX,
        Err(_) => true,
    }
}

/// `None` means ignore the key (unclosed bracket, leftover text, or empty parent).
fn split_key(key: &str) -> Option<Vec<&str>> {
    if key.is_empty() {
        return None;
    }
    let Some(first) = key.find('[') else {
        return Some(vec![key]);
    };
    let parent = key.get(..first)?;
    if parent.is_empty() {
        return None;
    }
    let mut segments = vec![parent];
    let mut rest = key.get(first..)?;
    while !rest.is_empty() {
        if !rest.starts_with('[') {
            return None;
        }
        let inner = rest.get(1..)?;
        let close = inner.find(']')?;
        let name = inner.get(..close)?;
        segments.push(name);
        rest = inner.get(close.saturating_add(1)..)?;
    }
    Some(segments)
}

fn parse_index(seg: &str) -> Option<u32> {
    if seg.is_empty() || !seg.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if seg.len() > 1 && seg.starts_with('0') {
        return None;
    }
    let index = seg.parse().ok()?;
    (index <= MAX_LIST_INDEX).then_some(index)
}

fn insert(node: &mut Building, path: &[&str], value: &str) -> Result<(), InsertError> {
    let Some((head, tail)) = path.split_first() else {
        return match node {
            Building::Object(map) if map.is_empty() => {
                *node = Building::Leaf(value.to_owned());
                Ok(())
            }
            Building::Leaf(_) | Building::Object(_) | Building::Push(_) | Building::Index(_) => {
                Err(InsertError::Shape(ParseError::DuplicateFindLeaf))
            }
        };
    };

    if head.is_empty() {
        return insert_push(node, tail, value);
    }
    if let Some(index) = parse_index(head) {
        return insert_index(node, index, tail, value);
    }
    insert_object(node, head, tail, value)
}

fn insert_object(
    node: &mut Building,
    key: &str,
    tail: &[&str],
    value: &str,
) -> Result<(), InsertError> {
    match node {
        Building::Object(map) => {
            let child = map
                .entry(key.to_owned())
                .or_insert_with(|| Building::Object(BTreeMap::new()));
            insert(child, tail, value)
        }
        Building::Leaf(_) => Err(InsertError::Shape(ParseError::DuplicateFindLeaf)),
        Building::Push(_) | Building::Index(_) => {
            Err(InsertError::Shape(ParseError::MixedFindArray))
        }
    }
}

fn insert_push(node: &mut Building, tail: &[&str], value: &str) -> Result<(), InsertError> {
    match node {
        Building::Object(map) if map.is_empty() => {
            *node = Building::Push(Vec::new());
            insert_push(node, tail, value)
        }
        Building::Push(items) => {
            let max_items = usize::try_from(MAX_LIST_INDEX)
                .unwrap_or(100)
                .saturating_add(1);
            if items.len() >= max_items {
                return Err(InsertError::Cap(ParseError::IndexTooLarge));
            }
            if tail.is_empty() {
                items.push(Building::Leaf(value.to_owned()));
                Ok(())
            } else {
                let mut child = Building::Object(BTreeMap::new());
                insert(&mut child, tail, value)?;
                items.push(child);
                Ok(())
            }
        }
        Building::Index(_) | Building::Leaf(_) | Building::Object(_) => {
            Err(InsertError::Shape(ParseError::MixedFindArray))
        }
    }
}

fn insert_index(
    node: &mut Building,
    index: u32,
    tail: &[&str],
    value: &str,
) -> Result<(), InsertError> {
    match node {
        Building::Object(map) if map.is_empty() => {
            *node = Building::Index(BTreeMap::new());
            insert_index(node, index, tail, value)
        }
        Building::Index(map) => {
            if map.contains_key(&index) && tail.is_empty() {
                return Err(InsertError::Shape(ParseError::DuplicateFindLeaf));
            }
            let child = map
                .entry(index)
                .or_insert_with(|| Building::Object(BTreeMap::new()));
            insert(child, tail, value)
        }
        Building::Push(_) | Building::Leaf(_) | Building::Object(_) => {
            Err(InsertError::Shape(ParseError::MixedFindArray))
        }
    }
}

fn compact(node: Building) -> Result<RawNode, InsertError> {
    match node {
        Building::Leaf(s) => Ok(RawNode::Leaf(s)),
        Building::Object(map) => {
            let mut out = BTreeMap::new();
            for (k, v) in map {
                out.insert(k, compact(v)?);
            }
            Ok(RawNode::Object(out))
        }
        Building::Push(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(compact(item)?);
            }
            Ok(RawNode::List(out))
        }
        Building::Index(map) => {
            let mut out = Vec::with_capacity(map.len());
            for (_, item) in map {
                out.push(compact(item)?);
            }
            Ok(RawNode::List(out))
        }
    }
}
