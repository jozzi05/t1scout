//! Typed filter trees, compiled regex patterns, sort keys and queries.

use regex::RegexBuilder;
use regex_syntax::ast::{Ast, Flag, Flags, FlagsItemKind};

use super::column::{Column, Shape, ValueType};
use super::{
    InvalidQuery, MAX_BINDS, MAX_FILTER_DEPTH, MAX_FILTER_LEAVES, MAX_FILTER_NODES, MAX_LIMIT,
    MAX_LIST_ITEMS, MAX_PATTERN_CHARS, MAX_REGEX_LEAVES, MAX_SORT_KEYS, PATTERN_SIZE_LIMIT,
};
use crate::number::FiniteF64;
use crate::time::EpochMillis;

/// A typed comparison or list operand. There is no `NULL` variant: parsers translate `null` to
/// [`Filter::Exists`].
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Int(i64),
    Real(FiniteF64),
    Instant(EpochMillis),
    Text(String),
    Bool(bool),
}

/// Comparison operators (`$eq` `$ne` `$gt` `$gte` `$lt` `$lte`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    Ne,
    Gt,
    Gte,
    Lt,
    Lte,
}

/// Whether a read hides soft-deleted rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    Live,
    All,
}

/// A filter tree over one collection's columns.
#[derive(Debug, Clone, PartialEq)]
pub enum Filter<C> {
    Cmp {
        col: C,
        op: CmpOp,
        value: Value,
    },
    /// `$in` (`negated: false`) / `$nin` (`true`).
    In {
        col: C,
        values: Vec<Value>,
        negated: bool,
    },
    Regex {
        col: C,
        pattern: Pattern,
    },
    Exists {
        col: C,
        exists: bool,
    },
    Not(Box<Filter<C>>),
    /// Empty `And` matches every row; empty `Or` matches none.
    And(Vec<Filter<C>>),
    Or(Vec<Filter<C>>),
}

/// Per-request cap on regex compiles. [`Pattern::new`] charges this before the length check, parse
/// or compile; a rejected pattern still uses budget. Starts with [`MAX_REGEX_LEAVES`] remaining.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegexBudget {
    remaining: usize,
}

impl RegexBudget {
    /// A fresh budget with [`MAX_REGEX_LEAVES`] compiles left.
    pub fn new() -> Self {
        Self {
            remaining: MAX_REGEX_LEAVES,
        }
    }

    fn charge(&mut self) -> Result<(), InvalidQuery> {
        if self.remaining == 0 {
            return Err(InvalidQuery::TooManyRegexes);
        }
        self.remaining -= 1;
        Ok(())
    }
}

impl Default for RegexBudget {
    fn default() -> Self {
        Self::new()
    }
}

/// User regex compiled in Rust with `regex` (ADR 0006 §4). Holds the exact text bound to SQLite
/// `REGEXP`.
///
/// Parsers should call [`Pattern::new`] inside their `spawn_blocking` parse step, passing one
/// [`RegexBudget`] for the request. The budget is charged before any length check, parse or
/// compile, so at most [`MAX_REGEX_LEAVES`] compiles run per request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern(String);

impl Pattern {
    /// Charges `budget` first ([`InvalidQuery::TooManyRegexes`] when it is used up), then rejects
    /// more than [`MAX_PATTERN_CHARS`] chars (counted before the `(?i)` prefix), then compiles
    /// `(?i)` + source (when `case_insensitive`) with
    /// `RegexBuilder::size_limit(PATTERN_SIZE_LIMIT)`. A rejected pattern still uses budget.
    ///
    /// Before compiling, the pattern is parsed and rejected when it uses a construct `regex` accepts
    /// with a different meaning than MongoDB PCRE: a repetition applied directly to another
    /// repetition (`a*+`; `(a*)+` stays legal) or the `(?R)` / `(?R:…)` flag.
    pub fn new(
        source: &str,
        case_insensitive: bool,
        budget: &mut RegexBudget,
    ) -> Result<Self, InvalidQuery> {
        budget.charge()?;
        if source.chars().count() > MAX_PATTERN_CHARS {
            return Err(InvalidQuery::PatternTooLong);
        }
        let compiled = if case_insensitive {
            let mut s = String::from("(?i)");
            s.push_str(source);
            s
        } else {
            source.to_owned()
        };
        reject_unsupported_syntax(&compiled)?;
        RegexBuilder::new(&compiled)
            .size_limit(PATTERN_SIZE_LIMIT)
            .build()
            .map_err(|_| InvalidQuery::Pattern)?;
        Ok(Self(compiled))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Sort direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Asc,
    Desc,
}

/// One sort key. The engine appends the core `id` after the caller's keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SortKey<C> {
    pub col: C,
    pub dir: Dir,
}

/// A validated search: filter, visibility, sort, limit and skip.
#[derive(Debug, Clone, PartialEq)]
pub struct Query<C> {
    pub filter: Filter<C>,
    pub visibility: Visibility,
    /// Without the final core `id`: the engine appends it in the last key's direction (`ASC` when
    /// empty).
    pub sort: Vec<SortKey<C>>,
    /// Must be in `1..=MAX_LIMIT`.
    pub limit: u32,
    /// Bound as `min(skip, i64::MAX)`.
    pub skip: u64,
}

impl<C: Column> Filter<C> {
    /// Pure checks in one bounded walk (depth and node count checked before descending): caps,
    /// value types, shapes. Returns filter bind count. Usable by parsers before acquiring a
    /// connection.
    ///
    /// Leaves are `Cmp`, `In`, `Regex` and `Exists` only; empty `And`/`Or` and `Not` are nodes, not
    /// leaves. Every variant is a node, including the root. The root has depth 1, so a leaf under
    /// 7 `Not`s (depth 8) is accepted and a leaf under 8 `Not`s is [`InvalidQuery::TooDeep`].
    /// Bind count is 1 per `Cmp`, `n` per `In` (0 when empty), 1 per `Regex` and 0 per `Exists`.
    /// Returns [`InvalidQuery::TooManyBinds`] when that count exceeds [`MAX_BINDS`].
    pub fn validate(&self) -> Result<usize, InvalidQuery> {
        let mut stack = vec![(self, 1usize)];
        let mut nodes = 0usize;
        let mut leaves = 0usize;
        let mut regexes = 0usize;
        let mut binds = 0usize;

        while let Some((node, depth)) = stack.pop() {
            nodes = nodes.saturating_add(1);
            if nodes > MAX_FILTER_NODES {
                return Err(InvalidQuery::TooManyNodes);
            }
            // Safety net: the root is depth 1, and `push_child` already rejects deeper children.
            if depth > MAX_FILTER_DEPTH {
                return Err(InvalidQuery::TooDeep);
            }

            match node {
                Filter::Cmp { col, value, .. } => {
                    count_leaf(&mut leaves)?;
                    check_plain(*col)?;
                    check_value(*col, value)?;
                    binds = binds.saturating_add(1);
                }
                Filter::In { col, values, .. } => {
                    count_leaf(&mut leaves)?;
                    check_plain(*col)?;
                    if values.len() > MAX_LIST_ITEMS {
                        return Err(InvalidQuery::ListTooLong);
                    }
                    for value in values {
                        check_value(*col, value)?;
                    }
                    binds = binds.saturating_add(values.len());
                }
                Filter::Regex { col, .. } => {
                    count_leaf(&mut leaves)?;
                    regexes = regexes.saturating_add(1);
                    if regexes > MAX_REGEX_LEAVES {
                        return Err(InvalidQuery::TooManyRegexes);
                    }
                    check_plain(*col)?;
                    if col.def().ty != ValueType::Text {
                        return Err(InvalidQuery::Operator);
                    }
                    binds = binds.saturating_add(1);
                }
                Filter::Exists { .. } => {
                    count_leaf(&mut leaves)?;
                }
                Filter::Not(inner) => {
                    push_child(&mut stack, inner, depth, nodes)?;
                }
                Filter::And(children) | Filter::Or(children) => {
                    for child in children {
                        push_child(&mut stack, child, depth, nodes)?;
                    }
                }
            }
        }

        if binds > MAX_BINDS {
            return Err(InvalidQuery::TooManyBinds);
        }
        Ok(binds)
    }
}

impl<C: Column> Query<C> {
    /// Validates `filter`, `sort`, `limit`, and total bind count (including `LIMIT`/`OFFSET` binds).
    /// Returns total bind count.
    ///
    /// Leaves are `Cmp`, `In`, `Regex` and `Exists` only; empty `And`/`Or` and `Not` are nodes, not
    /// leaves. Every variant is a node, including the root. The root has depth 1, so a leaf under
    /// 7 `Not`s (depth 8) is accepted and a leaf under 8 `Not`s is [`InvalidQuery::TooDeep`].
    /// Bind count is 1 per `Cmp`, `n` per `In` (0 when empty), 1 per `Regex` and 0 per `Exists`;
    /// this method adds 2 for `LIMIT` and `OFFSET`.
    pub fn validate(&self) -> Result<usize, InvalidQuery> {
        let filter_binds = self.filter.validate()?;
        if self.sort.len() > MAX_SORT_KEYS {
            return Err(InvalidQuery::TooManySortKeys);
        }
        for key in &self.sort {
            check_plain(key.col)?;
        }
        if !(1..=MAX_LIMIT).contains(&self.limit) {
            return Err(InvalidQuery::Limit);
        }
        let binds = filter_binds.saturating_add(2);
        if binds > MAX_BINDS {
            return Err(InvalidQuery::TooManyBinds);
        }
        Ok(binds)
    }
}

fn push_child<'a, C>(
    stack: &mut Vec<(&'a Filter<C>, usize)>,
    child: &'a Filter<C>,
    parent_depth: usize,
    nodes: usize,
) -> Result<(), InvalidQuery> {
    if nodes.saturating_add(stack.len()).saturating_add(1) > MAX_FILTER_NODES {
        return Err(InvalidQuery::TooManyNodes);
    }
    let child_depth = parent_depth.saturating_add(1);
    if child_depth > MAX_FILTER_DEPTH {
        return Err(InvalidQuery::TooDeep);
    }
    stack.push((child, child_depth));
    Ok(())
}

fn count_leaf(leaves: &mut usize) -> Result<(), InvalidQuery> {
    *leaves = leaves.saturating_add(1);
    if *leaves > MAX_FILTER_LEAVES {
        Err(InvalidQuery::TooManyLeaves)
    } else {
        Ok(())
    }
}

pub(super) fn check_plain<C: Column>(col: C) -> Result<(), InvalidQuery> {
    if col.def().shape == Shape::Presence {
        Err(InvalidQuery::Operator)
    } else {
        Ok(())
    }
}

fn check_value<C: Column>(col: C, value: &Value) -> Result<(), InvalidQuery> {
    match (col.def().ty, value) {
        (ValueType::Integer | ValueType::Real, Value::Int(_) | Value::Real(_))
        | (ValueType::Instant, Value::Instant(_))
        | (ValueType::Text, Value::Text(_))
        | (ValueType::Bool, Value::Bool(_)) => Ok(()),
        _ => Err(InvalidQuery::ValueType),
    }
}

fn reject_unsupported_syntax(pattern: &str) -> Result<(), InvalidQuery> {
    let ast = regex_syntax::ast::parse::Parser::new()
        .parse(pattern)
        .map_err(|_| InvalidQuery::Pattern)?;
    if ast_has_pcre_divergence(&ast) {
        Err(InvalidQuery::Pattern)
    } else {
        Ok(())
    }
}

/// Iterative walk: nested repetition (`a*+`) or any `Flag::CRLF` (`(?R)`, `(?R:x)`).
fn ast_has_pcre_divergence(root: &Ast) -> bool {
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        match node {
            Ast::Repetition(rep) => {
                if matches!(rep.ast.as_ref(), Ast::Repetition(_)) {
                    return true;
                }
                stack.push(rep.ast.as_ref());
            }
            Ast::Flags(set) => {
                if flags_have_crlf(&set.flags) {
                    return true;
                }
            }
            Ast::Group(group) => {
                if group.flags().is_some_and(flags_have_crlf) {
                    return true;
                }
                stack.push(group.ast.as_ref());
            }
            Ast::Alternation(alt) => stack.extend(alt.asts.iter()),
            Ast::Concat(concat) => stack.extend(concat.asts.iter()),
            Ast::Empty(_)
            | Ast::Literal(_)
            | Ast::Dot(_)
            | Ast::Assertion(_)
            | Ast::ClassUnicode(_)
            | Ast::ClassPerl(_)
            | Ast::ClassBracketed(_) => {}
        }
    }
    false
}

fn flags_have_crlf(flags: &Flags) -> bool {
    flags
        .items
        .iter()
        .any(|item| matches!(item.kind, FlagsItemKind::Flag(Flag::CRLF)))
}
