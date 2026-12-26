//! v3 search filters: `filter_parameters`, operators, allow-list, typed values, `re`.

use std::collections::{HashMap, HashSet};

use t1scout_core::query::{
    CmpOp, Column, FieldMap, Filter, MAX_FILTER_LEAVES, MAX_LIST_ITEMS, Pattern, RegexBudget,
    ValueType, Visibility,
};

use crate::cast::is_js_whitespace;
use crate::v3::params::V3Params;

use super::coerce::{Coerced, coerce_cmp, coerce_item, is_quoted, strip_quotes};
use super::error::SearchError;

const RESERVED: [&str; 8] = [
    "token",
    "sort",
    "sort$desc",
    "limit",
    "skip",
    "fields",
    "now",
    "filter_parameters",
];

#[cfg(test)]
thread_local! {
    static PACKED_SCAN_STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static PACKED_SCAN_COUNTING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(super) fn reset_packed_scan_steps() {
    PACKED_SCAN_STEPS.with(|steps| steps.set(0));
}

#[cfg(test)]
pub(super) fn packed_scan_steps() -> usize {
    PACKED_SCAN_STEPS.with(std::cell::Cell::get)
}

#[inline]
fn count_scan_step() {
    #[cfg(test)]
    PACKED_SCAN_COUNTING.with(|counting| {
        if counting.get() {
            PACKED_SCAN_STEPS.with(|steps| steps.set(steps.get().saturating_add(1)));
        }
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Eq,
    Ne,
    Gt,
    Gte,
    Lt,
    Lte,
    In,
    Nin,
    Re,
}

impl Op {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "eq" => Self::Eq,
            "ne" => Self::Ne,
            "gt" => Self::Gt,
            "gte" => Self::Gte,
            "lt" => Self::Lt,
            "lte" => Self::Lte,
            "in" => Self::In,
            "nin" => Self::Nin,
            "re" => Self::Re,
            _ => return None,
        })
    }

    fn cmp(self) -> Option<CmpOp> {
        Some(match self {
            Self::Eq => CmpOp::Eq,
            Self::Ne => CmpOp::Ne,
            Self::Gt => CmpOp::Gt,
            Self::Gte => CmpOp::Gte,
            Self::Lt => CmpOp::Lt,
            Self::Lte => CmpOp::Lte,
            Self::In | Self::Nin | Self::Re => return None,
        })
    }
}

/// Last `$` followed by an ASCII letter; operator is the letter run; leftover dropped.
/// No such suffix → operator `eq`.
pub(crate) fn split_operator(key: &str) -> (&str, &str) {
    let bytes = key.as_bytes();
    let mut i = bytes.len();
    while i > 0 {
        i = i.saturating_sub(1);
        count_scan_step();
        if bytes.get(i) != Some(&b'$') {
            continue;
        }
        let after = i.saturating_add(1);
        let Some(&first) = bytes.get(after) else {
            continue;
        };
        if !first.is_ascii_alphabetic() {
            continue;
        }
        let mut end = after.saturating_add(1);
        while bytes.get(end).is_some_and(u8::is_ascii_alphabetic) {
            count_scan_step();
            end = end.saturating_add(1);
        }
        let field = key.get(..i).unwrap_or("");
        let op = key.get(after..end).unwrap_or("eq");
        return (field, op);
    }
    (key, "eq")
}

fn is_reserved(key: &str) -> bool {
    RESERVED.contains(&key)
}

fn known_op(op: &str) -> bool {
    Op::parse(op).is_some()
}

/// One expanded filter pair. `value` is `None` when a packed piece had no `=`.
#[derive(Debug, Clone)]
struct RawFilter {
    raw_key: String,
    value: Option<String>,
    direct: bool,
}

fn expanded(params: &V3Params) -> Vec<RawFilter> {
    let mut out = Vec::new();
    for (key, value) in params.pairs() {
        if is_reserved(key) {
            if key == "filter_parameters" {
                for piece in expand_packed(value) {
                    out.push(piece);
                }
            }
            continue;
        }
        out.push(RawFilter {
            raw_key: key.clone(),
            value: Some(value.clone()),
            direct: true,
        });
    }
    out
}

/// Nightscout `filter_parameters`: split before whitespace-preceded `field$op=` with a known
/// operator; otherwise the whole text is one filter. Text before the first start is dropped.
/// Empty or whitespace-only packed text yields no filter (UNVERIFIED vs Nightscout).
/// When no start is found, Nightscout keeps the untrimmed text as one filter (`input.js:83-85`).
fn expand_packed(text: &str) -> Vec<RawFilter> {
    if text.trim_matches(is_js_whitespace).is_empty() {
        return Vec::new();
    }
    let starts = packed_starts(text);
    if starts.is_empty() {
        return vec![parse_packed_piece(text, false)];
    }
    let mut pieces = Vec::new();
    for (i, &start) in starts.iter().enumerate() {
        let end = starts
            .get(i.saturating_add(1))
            .copied()
            .unwrap_or(text.len());
        let slice = text.get(start..end).unwrap_or("");
        pieces.push(parse_packed_piece(slice, true));
    }
    pieces
}

fn char_at(text: &str, at: usize) -> Option<char> {
    text.get(at..).and_then(|rest| rest.chars().next())
}

/// One linear pass over whitespace-separated tokens. A token is a packed start only when its
/// first `=` comes before the token end (so the key has no JS whitespace) and the key has a
/// known `$`+letter operator. Each byte is visited a constant number of times.
fn packed_starts(text: &str) -> Vec<usize> {
    #[cfg(test)]
    PACKED_SCAN_COUNTING.with(|counting| counting.set(true));
    let mut starts = Vec::new();
    let mut i = 0;
    while i < text.len() {
        while let Some(c) = char_at(text, i) {
            count_scan_step();
            if !is_js_whitespace(c) {
                break;
            }
            i = i.saturating_add(c.len_utf8());
        }
        if i >= text.len() {
            break;
        }
        let token_start = i;
        let mut first_eq = None;
        while let Some(c) = char_at(text, i) {
            count_scan_step();
            if is_js_whitespace(c) {
                break;
            }
            if first_eq.is_none() && c == '=' {
                first_eq = Some(i);
            }
            i = i.saturating_add(c.len_utf8());
        }
        let Some(eq) = first_eq else {
            continue;
        };
        let key = text.get(token_start..eq).unwrap_or("");
        let (field, op) = split_operator(key);
        if field.len() != key.len() && known_op(op) {
            starts.push(token_start);
        }
    }
    #[cfg(test)]
    PACKED_SCAN_COUNTING.with(|counting| counting.set(false));
    starts
}

fn parse_packed_piece(piece: &str, trim: bool) -> RawFilter {
    let text = if trim {
        piece.trim_matches(is_js_whitespace)
    } else {
        piece
    };
    if let Some(eq) = text.find('=') {
        let key = text.get(..eq).unwrap_or("");
        let value = text.get(eq.saturating_add(1)..).unwrap_or("");
        RawFilter {
            raw_key: key.to_owned(),
            value: Some(value.to_owned()),
            direct: false,
        }
    } else {
        RawFilter {
            raw_key: text.to_owned(),
            value: None,
            direct: false,
        }
    }
}

fn check_operators_expanded(filters: &[RawFilter]) -> Result<(), SearchError> {
    for filter in filters {
        let (_, op) = split_operator(&filter.raw_key);
        if !known_op(op) {
            return Err(SearchError::unsupported_operator(op));
        }
    }
    Ok(())
}

/// Expanded filter pairs after `filter_parameters` is unpacked.
pub(crate) struct Expanded {
    filters: Vec<RawFilter>,
}

/// Expand `filter_parameters` once and check operators, in parameter order, before field lookup.
pub(crate) fn prepare(params: &V3Params) -> Result<Expanded, SearchError> {
    let filters = expanded(params);
    check_operators_expanded(&filters)?;
    Ok(Expanded { filters })
}

/// Operator check over every filter key, in parameter order, before field lookup.
#[cfg(test)]
pub(crate) fn check_operators(params: &V3Params) -> Result<(), SearchError> {
    prepare(params).map(|_| ())
}

fn build_expanded<C: Column>(
    mut expanded: Vec<RawFilter>,
    fields: &FieldMap<C>,
) -> Result<(Filter<C>, Visibility), SearchError> {
    expanded.retain(|f| split_operator(&f.raw_key).0 != "isValid");

    let mut direct_seen = HashSet::new();
    for filter in &expanded {
        if filter.direct && !direct_seen.insert(filter.raw_key.as_str()) {
            return Err(SearchError::Duplicate);
        }
    }

    let mut merged: Vec<RawFilter> = Vec::new();
    let mut raw_index: HashMap<String, usize> = HashMap::new();
    for filter in expanded {
        if let Some(&idx) = raw_index.get(&filter.raw_key) {
            if let Some(slot) = merged.get_mut(idx) {
                *slot = filter;
            }
        } else {
            raw_index.insert(filter.raw_key.clone(), merged.len());
            merged.push(filter);
        }
    }

    let mut by_field_op: Vec<(String, String, RawFilter)> = Vec::new();
    let mut field_op_index: HashMap<(String, String), usize> = HashMap::new();
    for filter in merged {
        let (field, op) = split_operator(&filter.raw_key);
        let field = field.to_owned();
        let op = op.to_owned();
        let key = (field.clone(), op.clone());
        if let Some(&idx) = field_op_index.get(&key) {
            if let Some(slot) = by_field_op.get_mut(idx) {
                slot.2 = filter;
            }
        } else {
            field_op_index.insert(key, by_field_op.len());
            by_field_op.push((field, op, filter));
        }
    }

    let mut leaves = Vec::new();
    let mut budget = RegexBudget::new();
    for (field, op_name, raw) in by_field_op {
        let col = fields.get(&field)?;
        let op = Op::parse(&op_name).ok_or_else(|| SearchError::unsupported_operator(&op_name))?;
        if let Some(leaf) = build_leaf(col, op, raw.value.as_deref(), &mut budget)? {
            if leaves.len() >= MAX_FILTER_LEAVES {
                return Err(SearchError::TooManyLeaves);
            }
            leaves.push(leaf);
        }
    }

    let tree = Filter::And(leaves);
    tree.validate()?;
    Ok((tree, Visibility::Live))
}

/// Build the filter tree from a list already expanded by [`prepare`].
pub(crate) fn build_from<C: Column>(
    expanded: Expanded,
    fields: &FieldMap<C>,
) -> Result<(Filter<C>, Visibility), SearchError> {
    build_expanded(expanded.filters, fields)
}

fn build_leaf<C: Column>(
    col: C,
    op: Op,
    value: Option<&str>,
    budget: &mut RegexBudget,
) -> Result<Option<Filter<C>>, SearchError> {
    let Some(raw) = value else {
        return match op {
            Op::Eq => Ok(Some(Filter::Exists { col, exists: false })),
            Op::Ne => Ok(Some(Filter::Exists { col, exists: true })),
            Op::In | Op::Nin | Op::Gt | Op::Gte | Op::Lt | Op::Lte | Op::Re => {
                Err(SearchError::ValueType)
            }
        };
    };

    match op {
        Op::Eq | Op::Ne | Op::Gt | Op::Gte | Op::Lt | Op::Lte => {
            let cmp = op.cmp().ok_or(SearchError::Operator)?;
            match coerce_cmp(col.def().ty, raw, cmp)? {
                Coerced::Value(v) => Ok(Some(Filter::Cmp {
                    col,
                    op: cmp,
                    value: v,
                })),
                Coerced::EmptyIn => Ok(Some(Filter::In {
                    col,
                    values: Vec::new(),
                    negated: false,
                })),
                Coerced::OmitLeaf => Ok(None),
            }
        }
        Op::In | Op::Nin => {
            let ty = col.def().ty;
            let whole = match ty {
                ValueType::Text | ValueType::Instant => strip_quotes(raw),
                ValueType::Real | ValueType::Integer | ValueType::Bool => {
                    if is_quoted(raw) {
                        return Err(SearchError::ValueType);
                    }
                    raw
                }
            };
            let mut values = Vec::new();
            for item in whole.split('|') {
                if values.len() >= MAX_LIST_ITEMS {
                    return Err(SearchError::ListTooLong);
                }
                if ty == ValueType::Instant {
                    if let Some(v) = coerce_item(ty, item)? {
                        values.push(v);
                    }
                } else {
                    values.push(coerce_item(ty, item)?.ok_or(SearchError::ValueType)?);
                }
            }
            Ok(Some(Filter::In {
                col,
                values,
                negated: op == Op::Nin,
            }))
        }
        Op::Re => {
            if col.def().ty != ValueType::Text {
                return Err(SearchError::Operator);
            }
            let pattern = Pattern::new(strip_quotes(raw), false, budget)?;
            Ok(Some(Filter::Regex { col, pattern }))
        }
    }
}

/// Wrapper: expand once, operator check, then build from the same list.
#[cfg(test)]
pub(crate) fn filter<C: Column>(
    params: &V3Params,
    fields: &FieldMap<C>,
) -> Result<(Filter<C>, Visibility), SearchError> {
    build_from(prepare(params)?, fields)
}
