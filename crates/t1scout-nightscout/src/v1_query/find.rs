//! Build a query-engine [`Filter`] from a decoded v1 `find` object.
//!
//! Dates, the 4-day window and `_id` widening are slice 135c. `$regex` is compiled here with one
//! [`RegexBudget`] created inside [`build`]. The call is sync and belongs in the endpoint's
//! `spawn_blocking`.

use std::collections::BTreeMap;

use t1scout_core::query::{
    CmpOp, Column, FieldMap, Filter, Pattern, RegexBudget, Value, ValueType, Visibility,
};

use super::Method;
use super::coerce::{coerce_value, exists_flag, slash_parts};
use super::error::{OperatorWhere, ParseError};
use super::qs::{RawFind, RawNode};

const JS_OPERATORS: [&str; 3] = ["$where", "$function", "$accumulator"];
const QUERY_OPERATORS: [&str; 2] = ["$and", "$or"];
const FIELD_OPERATORS: [&str; 12] = [
    "$eq", "$ne", "$gt", "$gte", "$lt", "$lte", "$in", "$nin", "$regex", "$options", "$exists",
    "$type",
];
/// `$and` / `$or` branch cap (same as filter leaves).
const MAX_LOGICAL_BRANCHES: usize = 32;

/// Per-collection mapping from Nightscout `find` names to engine columns.
pub(crate) struct V1Collection<C: Column> {
    pub fields: &'static FieldMap<C>,
    pub slash_regex: &'static [&'static str],
    pub default_visibility: Visibility,
}

/// Walk operators only (JS refusal, then the allow-list). Used by the client corpus.
pub(crate) fn check_operators(find: &RawFind) -> Result<(), ParseError> {
    refuse_javascript_find(find)?;
    allow_list_find(find)
}

/// Build a filter and visibility. No date rewrite, window or `_id` widening.
pub(crate) fn build<C: Column>(
    find: &RawFind,
    collection: &V1Collection<C>,
    method: Method,
) -> Result<(Filter<C>, Visibility), ParseError> {
    check_operators(find)?;
    let mut budget = RegexBudget::new();
    let filter = build_document(find.iter(), collection, &mut budget, true)?;
    filter.validate()?;
    Ok((filter, visibility_of(find, collection, method)))
}

fn visibility_of<C: Column>(
    find: &RawFind,
    collection: &V1Collection<C>,
    method: Method,
) -> Visibility {
    if method == Method::Delete || find.contains_key("isValid") {
        Visibility::All
    } else {
        collection.default_visibility
    }
}

fn refuse_javascript_find(find: &RawFind) -> Result<(), ParseError> {
    for (_, node) in find.iter() {
        refuse_javascript_node(node)?;
    }
    for (key, _) in find.iter() {
        if JS_OPERATORS.contains(&key) {
            return Err(ParseError::JavaScript);
        }
    }
    Ok(())
}

fn refuse_javascript_node(node: &RawNode) -> Result<(), ParseError> {
    match node {
        RawNode::Leaf(_) => Ok(()),
        RawNode::List(items) => {
            for item in items {
                refuse_javascript_node(item)?;
            }
            Ok(())
        }
        RawNode::Object(map) => {
            for (key, child) in map {
                if JS_OPERATORS.contains(&key.as_str()) {
                    return Err(ParseError::JavaScript);
                }
                refuse_javascript_node(child)?;
            }
            Ok(())
        }
    }
}

fn allow_list_find(find: &RawFind) -> Result<(), ParseError> {
    allow_list_document(find.iter())
}

fn allow_list_document<'a, I>(entries: I) -> Result<(), ParseError>
where
    I: Iterator<Item = (&'a str, &'a RawNode)>,
{
    for (key, node) in entries {
        if QUERY_OPERATORS.contains(&key) {
            allow_list_logical(node)?;
        } else if key.starts_with('$') {
            return Err(ParseError::unsupported(key, OperatorWhere::Query));
        } else {
            allow_list_predicate(node)?;
        }
    }
    Ok(())
}

fn allow_list_logical(node: &RawNode) -> Result<(), ParseError> {
    let Some(items) = node.as_list() else {
        return Err(ParseError::BadValue);
    };
    if items.len() > MAX_LOGICAL_BRANCHES {
        return Err(ParseError::BadValue);
    }
    for item in items {
        let Some(map) = item.as_object() else {
            return Err(ParseError::BadValue);
        };
        allow_list_document(map.iter().map(|(k, v)| (k.as_str(), v)))?;
    }
    Ok(())
}

fn allow_list_predicate(node: &RawNode) -> Result<(), ParseError> {
    match node {
        RawNode::Leaf(_) => Ok(()),
        RawNode::List(_) => Err(ParseError::BadValue),
        RawNode::Object(map) => {
            let mut dollar = false;
            let mut plain = None;
            for key in map.keys() {
                if key.starts_with('$') {
                    dollar = true;
                } else if plain.is_none() {
                    plain = Some(key.as_str());
                }
            }
            if let Some(op) = plain {
                if dollar {
                    return Err(ParseError::unsupported(op, OperatorWhere::FieldFilter));
                }
                return Err(ParseError::UnknownField);
            }
            if !dollar {
                return Err(ParseError::UnknownField);
            }
            for key in map.keys() {
                if !FIELD_OPERATORS.contains(&key.as_str()) {
                    return Err(ParseError::unsupported(key, OperatorWhere::FieldFilter));
                }
            }
            Ok(())
        }
    }
}

fn build_document<'a, C, I>(
    entries: I,
    collection: &V1Collection<C>,
    budget: &mut RegexBudget,
    top_level: bool,
) -> Result<Filter<C>, ParseError>
where
    C: Column,
    I: Iterator<Item = (&'a str, &'a RawNode)>,
{
    let mut parts = Vec::new();
    for (key, node) in entries {
        if key == "$and" {
            parts.push(build_logical(node, collection, budget, true)?);
        } else if key == "$or" {
            parts.push(build_logical(node, collection, budget, false)?);
        } else {
            parts.push(build_field(key, node, collection, budget, top_level)?);
        }
    }
    Ok(and_all(parts))
}

fn build_logical<C: Column>(
    node: &RawNode,
    collection: &V1Collection<C>,
    budget: &mut RegexBudget,
    is_and: bool,
) -> Result<Filter<C>, ParseError> {
    let Some(items) = node.as_list() else {
        return Err(ParseError::BadValue);
    };
    let mut branches = Vec::with_capacity(items.len());
    for item in items {
        let Some(map) = item.as_object() else {
            return Err(ParseError::BadValue);
        };
        branches.push(build_document(
            map.iter().map(|(k, v)| (k.as_str(), v)),
            collection,
            budget,
            false,
        )?);
    }
    if is_and {
        Ok(Filter::And(branches))
    } else {
        Ok(Filter::Or(branches))
    }
}

fn build_field<C: Column>(
    name: &str,
    node: &RawNode,
    collection: &V1Collection<C>,
    budget: &mut RegexBudget,
    top_level: bool,
) -> Result<Filter<C>, ParseError> {
    let col = collection
        .fields
        .get(name)
        .map_err(|_| ParseError::UnknownField)?;
    match node {
        RawNode::Leaf(value) => equality_or_slash(name, col, value, collection, budget, top_level),
        RawNode::List(_) => Err(ParseError::BadValue),
        RawNode::Object(map) => build_field_ops(name, col, map, collection, budget, top_level),
    }
}

fn equality_or_slash<C: Column>(
    name: &str,
    col: C,
    value: &str,
    collection: &V1Collection<C>,
    budget: &mut RegexBudget,
    top_level: bool,
) -> Result<Filter<C>, ParseError> {
    if top_level
        && collection.slash_regex.contains(&name)
        && let Some(filter) = slash_filter(col, value, budget, false)?
    {
        return Ok(filter);
    }
    Ok(Filter::Cmp {
        col,
        op: CmpOp::Eq,
        value: coerce_for(col, value)?,
    })
}

fn build_field_ops<C: Column>(
    name: &str,
    col: C,
    map: &BTreeMap<String, RawNode>,
    collection: &V1Collection<C>,
    budget: &mut RegexBudget,
    top_level: bool,
) -> Result<Filter<C>, ParseError> {
    if map.contains_key("$type") {
        return Err(ParseError::BadValue);
    }
    if map.contains_key("$options") && !map.contains_key("$regex") {
        return Err(ParseError::BadValue);
    }
    let mut parts = Vec::new();
    if let Some(regex_node) = map.get("$regex") {
        parts.push(build_regex(col, regex_node, map.get("$options"), budget)?);
    }
    for (key, node) in map {
        match key.as_str() {
            "$regex" | "$options" | "$type" => {}
            "$eq" => {
                let value = leaf_of(node)?;
                parts.push(eq_or_slash(
                    name, col, value, collection, budget, top_level, false,
                )?);
            }
            "$ne" => {
                let value = leaf_of(node)?;
                parts.push(eq_or_slash(
                    name, col, value, collection, budget, top_level, true,
                )?);
            }
            "$gt" => parts.push(cmp_leaf(col, CmpOp::Gt, node)?),
            "$gte" => parts.push(cmp_leaf(col, CmpOp::Gte, node)?),
            "$lt" => parts.push(cmp_leaf(col, CmpOp::Lt, node)?),
            "$lte" => parts.push(cmp_leaf(col, CmpOp::Lte, node)?),
            "$in" => parts.push(in_list(
                name, col, node, collection, budget, top_level, false,
            )?),
            "$nin" => parts.push(in_list(
                name, col, node, collection, budget, top_level, true,
            )?),
            "$exists" => {
                let raw = leaf_of(node)?;
                parts.push(Filter::Exists {
                    col,
                    exists: exists_flag(raw),
                });
            }
            _ => return Err(ParseError::unsupported(key, OperatorWhere::FieldFilter)),
        }
    }
    Ok(and_all(parts))
}

fn eq_or_slash<C: Column>(
    name: &str,
    col: C,
    value: &str,
    collection: &V1Collection<C>,
    budget: &mut RegexBudget,
    top_level: bool,
    negated: bool,
) -> Result<Filter<C>, ParseError> {
    if top_level
        && collection.slash_regex.contains(&name)
        && let Some(filter) = slash_filter(col, value, budget, negated)?
    {
        return Ok(filter);
    }
    Ok(Filter::Cmp {
        col,
        op: if negated { CmpOp::Ne } else { CmpOp::Eq },
        value: coerce_for(col, value)?,
    })
}

fn cmp_leaf<C: Column>(col: C, op: CmpOp, node: &RawNode) -> Result<Filter<C>, ParseError> {
    let value = leaf_of(node)?;
    Ok(Filter::Cmp {
        col,
        op,
        value: coerce_for(col, value)?,
    })
}

fn in_list<C: Column>(
    name: &str,
    col: C,
    node: &RawNode,
    collection: &V1Collection<C>,
    budget: &mut RegexBudget,
    top_level: bool,
    negated: bool,
) -> Result<Filter<C>, ParseError> {
    let items: Vec<&str> = match node {
        RawNode::Leaf(_) => return Err(ParseError::BadValue),
        RawNode::List(list) => {
            let mut out = Vec::with_capacity(list.len());
            for item in list {
                out.push(leaf_of(item)?);
            }
            out
        }
        RawNode::Object(_) => return Err(ParseError::BadValue),
    };
    let slash = top_level && collection.slash_regex.contains(&name);
    if slash && items.iter().any(|item| slash_parts(item).is_some()) {
        let mut parts = Vec::with_capacity(items.len());
        for item in items {
            if let Some(filter) = slash_filter(col, item, budget, false)? {
                parts.push(filter);
            } else {
                parts.push(Filter::Cmp {
                    col,
                    op: CmpOp::Eq,
                    value: coerce_for(col, item)?,
                });
            }
        }
        let combined = if parts.len() == 1 {
            parts.pop().unwrap_or(Filter::Or(vec![]))
        } else {
            Filter::Or(parts)
        };
        return Ok(if negated {
            Filter::Not(Box::new(combined))
        } else {
            combined
        });
    }
    let mut values = Vec::with_capacity(items.len());
    for item in items {
        values.push(coerce_for(col, item)?);
    }
    Ok(Filter::In {
        col,
        values,
        negated,
    })
}

fn slash_filter<C: Column>(
    col: C,
    value: &str,
    budget: &mut RegexBudget,
    negated: bool,
) -> Result<Option<Filter<C>>, ParseError> {
    let Some((pattern, flags)) = slash_parts(value) else {
        return Ok(None);
    };
    if col.def().ty != ValueType::Text {
        return Err(ParseError::BadValue);
    }
    let case_insensitive = match flags {
        "" => false,
        "i" => true,
        _ => return Err(ParseError::BadRegex),
    };
    let compiled = Pattern::new(pattern, case_insensitive, budget).map_err(map_pattern)?;
    let filter = Filter::Regex {
        col,
        pattern: compiled,
    };
    Ok(Some(if negated {
        Filter::Not(Box::new(filter))
    } else {
        filter
    }))
}

fn build_regex<C: Column>(
    col: C,
    regex_node: &RawNode,
    options_node: Option<&RawNode>,
    budget: &mut RegexBudget,
) -> Result<Filter<C>, ParseError> {
    let source = leaf_of(regex_node)?;
    let case_insensitive = match options_node {
        None => false,
        Some(node) => {
            let flags = leaf_of(node)?;
            match flags {
                "" => false,
                "i" => true,
                _ => return Err(ParseError::BadRegex),
            }
        }
    };
    let pattern = Pattern::new(source, case_insensitive, budget).map_err(map_pattern)?;
    Ok(Filter::Regex { col, pattern })
}

fn coerce_for<C: Column>(col: C, raw: &str) -> Result<Value, ParseError> {
    coerce_value(raw, col.def().ty)
}

fn leaf_of(node: &RawNode) -> Result<&str, ParseError> {
    node.as_leaf().ok_or(ParseError::BadValue)
}

fn and_all<C>(mut parts: Vec<Filter<C>>) -> Filter<C> {
    match parts.len() {
        0 => Filter::And(Vec::new()),
        1 => parts.pop().unwrap_or(Filter::And(Vec::new())),
        _ => Filter::And(parts),
    }
}

fn map_pattern(err: t1scout_core::query::InvalidQuery) -> ParseError {
    match err {
        t1scout_core::query::InvalidQuery::Pattern => ParseError::BadRegex,
        other => ParseError::Invalid(other),
    }
}
