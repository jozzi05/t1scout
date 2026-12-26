//! Pure tests: allow-list, caps, typing, regex rejection. No SQLite.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use super::columns::{FIXTURE_FIELD_NAMES, FIXTURE_FIELDS, FixtureColumn, FixtureExtColumn};
use crate::number::FiniteF64;
use crate::query::{
    CmpOp, Column, Dir, Field, Filter, InvalidQuery, MAX_BINDS, MAX_FILTER_DEPTH,
    MAX_FILTER_LEAVES, MAX_FILTER_NODES, MAX_LIMIT, MAX_LIST_ITEMS, MAX_PATTERN_CHARS,
    MAX_REGEX_LEAVES, MAX_SORT_KEYS, Pattern, Query, QueryError, RegexBudget, SortKey, Value,
    Visibility,
};
use crate::time::EpochMillis;

const MARKER: &str = "HOSTILE_MARKER_xyz";

fn real(x: f64) -> FiniteF64 {
    FiniteF64::try_from(x).expect("finite")
}

fn exists_device() -> Filter<FixtureColumn> {
    Filter::Exists {
        col: FixtureColumn::Device,
        exists: true,
    }
}

fn glucose_in(n: usize) -> Filter<FixtureColumn> {
    Filter::In {
        col: FixtureColumn::Glucose,
        values: (0..n)
            .map(|i| Value::Int(i64::try_from(i).expect("list index fits i64")))
            .collect(),
        negated: false,
    }
}

fn glucose_cmp() -> Filter<FixtureColumn> {
    Filter::Cmp {
        col: FixtureColumn::Glucose,
        op: CmpOp::Eq,
        value: Value::Int(100),
    }
}

fn query(filter: Filter<FixtureColumn>) -> Query<FixtureColumn> {
    Query {
        filter,
        visibility: Visibility::Live,
        sort: vec![],
        limit: 1000,
        skip: 0,
    }
}

fn nest_not(leaf: Filter<FixtureColumn>, n: usize) -> Filter<FixtureColumn> {
    let mut filter = leaf;
    for _ in 0..n {
        filter = Filter::Not(Box::new(filter));
    }
    filter
}

fn dismantle_nots(mut filter: Filter<FixtureColumn>) {
    while let Filter::Not(inner) = filter {
        filter = *inner;
    }
}

fn compile(source: &str, case_insensitive: bool) -> Result<Pattern, InvalidQuery> {
    Pattern::new(source, case_insensitive, &mut RegexBudget::new())
}

fn regex_device() -> Filter<FixtureColumn> {
    Filter::Regex {
        col: FixtureColumn::Device,
        pattern: compile("a", false).expect("pattern"),
    }
}

#[test]
fn h1_unknown_fields_are_rejected_without_echoing_the_name() {
    let huge = "a".repeat(10 * 1024);
    let unknown = [
        "a;DROP",
        "$where",
        "extra",
        "json_extract(extra,'$.a')",
        "measured_at",
        "i.measured_at",
        "DATE",
        "date ",
        "date\0",
        "sgv.x",
        "",
        huge.as_str(),
    ];
    for name in unknown {
        let err = FIXTURE_FIELDS.get(name).expect_err(name);
        assert_eq!(err, InvalidQuery::UnknownField);
        assert_eq!(err.to_string(), "unknown or unsupported field");
        if !name.is_empty() {
            assert!(
                !err.to_string().contains(name),
                "error echoed hostile field name"
            );
        }
    }
    assert_eq!(FIXTURE_FIELDS.get("date"), Ok(FixtureColumn::MeasuredAt));
    assert_eq!(FIXTURE_FIELDS.get("type"), Ok(FixtureColumn::Kind));
    assert_eq!(FIXTURE_FIELDS.get("sgv"), Ok(FixtureColumn::Glucose));
    assert_eq!(FIXTURE_FIELDS.get("trend"), Ok(FixtureColumn::Trend));
    assert_eq!(FIXTURE_FIELDS.get("device"), Ok(FixtureColumn::Device));
    assert_eq!(FIXTURE_FIELDS.get("is_cal"), Ok(FixtureColumn::IsCal));
    assert_eq!(
        FIXTURE_FIELDS.get("deleted_at"),
        Ok(FixtureColumn::DeletedAt)
    );
    assert_eq!(FIXTURE_FIELDS.get("has_parts"), Ok(FixtureColumn::HasParts));
}

#[test]
fn h1b_field_map_names_are_unique() {
    let mut seen = HashSet::new();
    for (name, _) in FIXTURE_FIELD_NAMES {
        assert!(seen.insert(*name), "duplicate FieldMap name {name}");
    }
    assert_eq!(seen.len(), FIXTURE_FIELD_NAMES.len());
}

#[test]
fn v1_filter_leaf_cap() {
    let ok = Filter::And((0..MAX_FILTER_LEAVES).map(|_| exists_device()).collect());
    assert!(query(ok).validate().is_ok());
    let too_many = Filter::And(
        (0..MAX_FILTER_LEAVES + 1)
            .map(|_| exists_device())
            .collect(),
    );
    assert_eq!(query(too_many).validate(), Err(InvalidQuery::TooManyLeaves));
}

#[test]
fn v2_in_list_length_cap() {
    let ok = Filter::In {
        col: FixtureColumn::Kind,
        values: (0..MAX_LIST_ITEMS)
            .map(|_| Value::Text("sgv".into()))
            .collect(),
        negated: false,
    };
    assert!(query(ok).validate().is_ok());
    let too_long = Filter::In {
        col: FixtureColumn::Kind,
        values: (0..MAX_LIST_ITEMS + 1)
            .map(|_| Value::Text("sgv".into()))
            .collect(),
        negated: false,
    };
    assert_eq!(query(too_long).validate(), Err(InvalidQuery::ListTooLong));
}

#[test]
fn v3_pattern_length_counts_characters() {
    assert!(compile(&"a".repeat(MAX_PATTERN_CHARS), false).is_ok());
    assert!(compile(&"é".repeat(MAX_PATTERN_CHARS), false).is_ok());
    assert_eq!(
        compile(&"a".repeat(MAX_PATTERN_CHARS + 1), false),
        Err(InvalidQuery::PatternTooLong)
    );
    assert!(compile(&"a".repeat(MAX_PATTERN_CHARS), true).is_ok());
}

#[test]
fn v4_bind_count_includes_limit_and_offset() {
    let mut children: Vec<Filter<FixtureColumn>> =
        (0..5).map(|_| glucose_in(MAX_LIST_ITEMS)).collect();
    children.extend((0..10).map(|_| glucose_cmp()));
    let filter = Filter::And(children);
    assert_eq!(filter.validate(), Ok(510));
    assert_eq!(query(filter.clone()).validate(), Ok(MAX_BINDS));

    let mut over: Vec<Filter<FixtureColumn>> = (0..5).map(|_| glucose_in(MAX_LIST_ITEMS)).collect();
    over.extend((0..11).map(|_| glucose_cmp()));
    assert_eq!(
        query(Filter::And(over)).validate(),
        Err(InvalidQuery::TooManyBinds)
    );

    let empty_in = Filter::In {
        col: FixtureColumn::Kind,
        values: vec![],
        negated: false,
    };
    assert_eq!(empty_in.validate(), Ok(0));
}

#[test]
fn filter_validate_enforces_bind_cap() {
    let mut at_cap: Vec<Filter<FixtureColumn>> =
        (0..5).map(|_| glucose_in(MAX_LIST_ITEMS)).collect();
    at_cap.extend((0..12).map(|_| glucose_cmp()));
    let filter = Filter::And(at_cap);
    assert_eq!(filter.validate(), Ok(MAX_BINDS));
    assert_eq!(query(filter).validate(), Err(InvalidQuery::TooManyBinds));

    let mut over: Vec<Filter<FixtureColumn>> = (0..5).map(|_| glucose_in(MAX_LIST_ITEMS)).collect();
    over.extend((0..13).map(|_| glucose_cmp()));
    assert_eq!(
        Filter::And(over).validate(),
        Err(InvalidQuery::TooManyBinds)
    );
}

#[test]
fn v5_filter_depth_cap() {
    let depth_8 = nest_not(exists_device(), 7);
    assert!(query(depth_8).validate().is_ok());
    let depth_9 = nest_not(exists_device(), 8);
    assert_eq!(query(depth_9).validate(), Err(InvalidQuery::TooDeep));
}

#[test]
fn v5b_deep_not_chain_stops_without_walking_or_overflowing() {
    let deep = nest_not(exists_device(), 10_000);
    assert_eq!(deep.validate(), Err(InvalidQuery::TooDeep));
    dismantle_nots(deep);
}

#[test]
fn v6_sort_key_cap() {
    let key = SortKey {
        col: FixtureColumn::MeasuredAt,
        dir: Dir::Asc,
    };
    let mut q = query(Filter::And(vec![]));
    q.sort = vec![key; MAX_SORT_KEYS];
    assert!(q.validate().is_ok());
    q.sort = vec![key; MAX_SORT_KEYS + 1];
    assert_eq!(q.validate(), Err(InvalidQuery::TooManySortKeys));
}

#[test]
fn v7_limit_range() {
    let mut q = query(Filter::And(vec![]));
    q.limit = 0;
    assert_eq!(q.validate(), Err(InvalidQuery::Limit));
    q.limit = MAX_LIMIT + 1;
    assert_eq!(q.validate(), Err(InvalidQuery::Limit));
    q.limit = 1;
    assert!(q.validate().is_ok());
    q.limit = MAX_LIMIT;
    assert!(q.validate().is_ok());
}

#[test]
fn v8_value_type_mismatches() {
    let cases = [
        Filter::Cmp {
            col: FixtureColumn::MeasuredAt,
            op: CmpOp::Eq,
            value: Value::Text("2026-01-15".into()),
        },
        Filter::Cmp {
            col: FixtureColumn::Device,
            op: CmpOp::Eq,
            value: Value::Int(1),
        },
        Filter::Cmp {
            col: FixtureColumn::IsCal,
            op: CmpOp::Eq,
            value: Value::Int(1),
        },
        Filter::In {
            col: FixtureColumn::Kind,
            values: vec![Value::Text("sgv".into()), Value::Int(1)],
            negated: false,
        },
    ];
    for filter in cases {
        assert_eq!(filter.validate(), Err(InvalidQuery::ValueType));
    }
}

#[test]
fn v8b_accepted_value_types() {
    let cases = [
        Filter::Cmp {
            col: FixtureColumn::Glucose,
            op: CmpOp::Eq,
            value: Value::Int(100),
        },
        Filter::Cmp {
            col: FixtureColumn::Trend,
            op: CmpOp::Eq,
            value: Value::Real(real(4.0)),
        },
        Filter::Cmp {
            col: FixtureColumn::MeasuredAt,
            op: CmpOp::Eq,
            value: Value::Instant(EpochMillis::new(i64::MAX)),
        },
        Filter::Cmp {
            col: FixtureColumn::IsCal,
            op: CmpOp::Eq,
            value: Value::Bool(true),
        },
    ];
    for filter in cases {
        assert!(filter.validate().is_ok());
    }
}

#[test]
fn v9_operators_rejected_on_wrong_shape_or_type() {
    let regex_on_glucose = Filter::Regex {
        col: FixtureColumn::Glucose,
        pattern: compile("a", false).expect("pattern"),
    };
    assert_eq!(regex_on_glucose.validate(), Err(InvalidQuery::Operator));

    let cmp_presence = Filter::Cmp {
        col: FixtureColumn::HasParts,
        op: CmpOp::Eq,
        value: Value::Bool(true),
    };
    assert_eq!(cmp_presence.validate(), Err(InvalidQuery::Operator));

    let in_presence = Filter::In {
        col: FixtureColumn::HasParts,
        values: vec![Value::Bool(true)],
        negated: false,
    };
    assert_eq!(in_presence.validate(), Err(InvalidQuery::Operator));

    let mut q = query(Filter::And(vec![]));
    q.sort = vec![SortKey {
        col: FixtureColumn::HasParts,
        dir: Dir::Asc,
    }];
    assert_eq!(q.validate(), Err(InvalidQuery::Operator));
}

#[test]
fn v9b_exists_on_presence_column() {
    let filter = Filter::Exists {
        col: FixtureColumn::HasParts,
        exists: true,
    };
    assert!(filter.validate().is_ok());
}

#[test]
fn v11_regex_leaf_cap() {
    let ok = Filter::And((0..MAX_REGEX_LEAVES).map(|_| regex_device()).collect());
    assert!(query(ok).validate().is_ok());
    let too_many = Filter::And((0..MAX_REGEX_LEAVES + 1).map(|_| regex_device()).collect());
    assert_eq!(
        query(too_many).validate(),
        Err(InvalidQuery::TooManyRegexes)
    );
}

#[test]
fn v12_filter_node_cap() {
    let ok = Filter::Or((0..127).map(|_| Filter::And(vec![])).collect());
    assert!(query(ok).validate().is_ok());
    let too_many = Filter::Or((0..128).map(|_| Filter::And(vec![])).collect());
    assert_eq!(query(too_many).validate(), Err(InvalidQuery::TooManyNodes));
}

#[test]
fn v12b_million_empty_ands_stop_early() {
    let flood = Filter::Or(
        (0..1_000_000)
            .map(|_| Filter::<FixtureColumn>::And(vec![]))
            .collect(),
    );
    let start = Instant::now();
    let result = flood.validate();
    let elapsed = start.elapsed();
    assert_eq!(result, Err(InvalidQuery::TooManyNodes));
    // Guards the push-time node check in `push_child`: without it, validate would push all
    // 1 000 000 children and still return TooManyNodes, but only after tens of milliseconds.
    assert!(
        elapsed < Duration::from_millis(5),
        "validate took {elapsed:?}"
    );
}

#[test]
fn v13_thirty_two_not_exists_is_within_node_and_leaf_caps() {
    let filter = Filter::And(
        (0..MAX_FILTER_LEAVES)
            .map(|_| Filter::Not(Box::new(exists_device())))
            .collect(),
    );
    assert!(query(filter).validate().is_ok());
}

#[test]
fn r0_javascript_only_and_invalid_patterns_rejected() {
    let rejected = [
        "(", "(?=a)", "(?!a)", "(?<=a)b", "(?<!a)b", r"(a)\1", r"\k<n>", "a{", r"\Qa\E", "a*+",
        "(?>a)", "(?R)", "(?R:x)", "[^]", r"\cJ",
    ];
    for pattern in rejected {
        assert_eq!(
            compile(pattern, false),
            Err(InvalidQuery::Pattern),
            "{pattern}"
        );
    }

    let accepted = [
        "Change",
        "^Site",
        r"\p{Greek}",
        "[[:alpha:]]+",
        "(?i)x",
        "a\\x00b",
        "a\0b",
        "(a*)+",
        "a*?",
    ];
    for pattern in accepted {
        assert!(
            compile(pattern, false).is_ok(),
            "{pattern} should be accepted"
        );
    }
}

#[test]
fn r3_compiled_size_limit() {
    assert_eq!(compile(r"\w{1000}", false), Err(InvalidQuery::Pattern));
    assert_eq!(compile(r"\w{30}", false), Err(InvalidQuery::Pattern));
    assert!(compile(r"\w{20}", false).is_ok());
}

#[test]
fn r4_case_insensitive_prefix_is_stored() {
    assert_eq!(
        compile("change", true).expect("pattern").as_str(),
        "(?i)change"
    );
    assert_eq!(
        compile("change", false).expect("pattern").as_str(),
        "change"
    );
}

#[test]
fn r5_fifth_pattern_on_one_budget_is_too_many_regexes() {
    let mut budget = RegexBudget::new();
    for _ in 0..MAX_REGEX_LEAVES {
        assert!(Pattern::new("a", false, &mut budget).is_ok());
    }
    assert_eq!(
        Pattern::new("(", false, &mut budget),
        Err(InvalidQuery::TooManyRegexes)
    );
}

#[test]
fn r5b_rejected_pattern_uses_budget() {
    let mut budget = RegexBudget::new();
    for _ in 0..MAX_REGEX_LEAVES {
        assert_eq!(
            Pattern::new(r"\w{24}", false, &mut budget),
            Err(InvalidQuery::Pattern)
        );
    }
    assert_eq!(
        Pattern::new("a", false, &mut budget),
        Err(InvalidQuery::TooManyRegexes)
    );
}

#[test]
fn x5_extension_fields_are_always_nullable() {
    let ext = FixtureExtColumn::ExtId.def();
    assert!(!ext.nullable);
    let joined = Field::<FixtureColumn, FixtureExtColumn>::Ext(FixtureExtColumn::ExtId).def();
    assert!(joined.nullable);
    assert_eq!(joined.sql, ext.sql);
    assert_eq!(joined.ty, ext.ty);
    assert_eq!(joined.shape, ext.shape);

    for col in [
        FixtureColumn::MeasuredAt,
        FixtureColumn::Kind,
        FixtureColumn::Glucose,
        FixtureColumn::Trend,
        FixtureColumn::Device,
        FixtureColumn::IsCal,
        FixtureColumn::DeletedAt,
        FixtureColumn::IsLive,
        FixtureColumn::HasParts,
    ] {
        assert_eq!(
            Field::<FixtureColumn, FixtureExtColumn>::Core(col).def(),
            col.def()
        );
    }

    for col in [
        FixtureExtColumn::ExtId,
        FixtureExtColumn::ClientId,
        FixtureExtColumn::DateStringAt,
    ] {
        let def = col.def();
        let joined = Field::<FixtureColumn, FixtureExtColumn>::Ext(col).def();
        assert!(joined.nullable);
        assert_eq!(joined.sql, def.sql);
        assert_eq!(joined.ty, def.ty);
        assert_eq!(joined.shape, def.shape);
    }
}

#[test]
fn error_texts_are_static_and_omit_hostile_input() {
    let unknown = FIXTURE_FIELDS.get(MARKER).expect_err("unknown").to_string();
    assert_eq!(unknown, "unknown or unsupported field");
    assert!(!unknown.contains(MARKER));

    let value_type = Filter::Cmp {
        col: FixtureColumn::Glucose,
        op: CmpOp::Eq,
        value: Value::Text(MARKER.into()),
    }
    .validate()
    .expect_err("type")
    .to_string();
    assert_eq!(value_type, "value does not match the field's type");
    assert!(!value_type.contains(MARKER));

    let operator = Filter::Regex {
        col: FixtureColumn::Glucose,
        pattern: compile(MARKER, false).expect("pattern"),
    }
    .validate()
    .expect_err("operator")
    .to_string();
    assert_eq!(operator, "operator is not supported on this field");
    assert!(!operator.contains(MARKER));

    let pattern = compile(&format!("({MARKER}"), false)
        .expect_err("pattern")
        .to_string();
    assert_eq!(pattern, "invalid or unsupported regular expression");
    assert!(!pattern.contains(MARKER));

    let too_long_src = format!("{MARKER}{}", "a".repeat(MAX_PATTERN_CHARS));
    let too_long = compile(&too_long_src, false)
        .expect_err("too long")
        .to_string();
    assert_eq!(
        too_long,
        format!("regular expression is longer than {MAX_PATTERN_CHARS} characters")
    );
    assert!(!too_long.contains(MARKER));

    let leaves = Filter::And(
        (0..MAX_FILTER_LEAVES + 1)
            .map(|_| Filter::Cmp {
                col: FixtureColumn::Device,
                op: CmpOp::Eq,
                value: Value::Text(MARKER.into()),
            })
            .collect(),
    )
    .validate()
    .expect_err("leaves")
    .to_string();
    assert_eq!(
        leaves,
        format!("filter has more than {MAX_FILTER_LEAVES} conditions")
    );
    assert!(!leaves.contains(MARKER));

    let nodes = Filter::Or(
        (0..MAX_FILTER_NODES)
            .map(|_| Filter::<FixtureColumn>::And(vec![]))
            .collect(),
    )
    .validate()
    .expect_err("nodes")
    .to_string();
    assert_eq!(
        nodes,
        format!("filter has more than {MAX_FILTER_NODES} nodes")
    );

    let regexes = Filter::And(
        (0..MAX_REGEX_LEAVES + 1)
            .map(|_| Filter::Regex {
                col: FixtureColumn::Device,
                pattern: compile(MARKER, false).expect("pattern"),
            })
            .collect(),
    )
    .validate()
    .expect_err("regexes")
    .to_string();
    assert_eq!(
        regexes,
        format!("filter has more than {MAX_REGEX_LEAVES} regular expressions")
    );
    assert!(!regexes.contains(MARKER));

    let list = Filter::In {
        col: FixtureColumn::Device,
        values: (0..MAX_LIST_ITEMS + 1)
            .map(|_| Value::Text(MARKER.into()))
            .collect(),
        negated: false,
    }
    .validate()
    .expect_err("list")
    .to_string();
    assert_eq!(list, format!("list has more than {MAX_LIST_ITEMS} items"));
    assert!(!list.contains(MARKER));

    let deep = nest_not(
        Filter::Cmp {
            col: FixtureColumn::Device,
            op: CmpOp::Eq,
            value: Value::Text(MARKER.into()),
        },
        MAX_FILTER_DEPTH,
    );
    let too_deep = deep.validate().expect_err("deep").to_string();
    dismantle_nots(deep);
    assert_eq!(
        too_deep,
        format!("filter nests deeper than {MAX_FILTER_DEPTH} levels")
    );
    assert!(!too_deep.contains(MARKER));

    let mut over: Vec<Filter<FixtureColumn>> = (0..5).map(|_| glucose_in(MAX_LIST_ITEMS)).collect();
    over.push(Filter::Cmp {
        col: FixtureColumn::Device,
        op: CmpOp::Eq,
        value: Value::Text(MARKER.into()),
    });
    over.extend((0..10).map(|_| glucose_cmp()));
    let binds = query(Filter::And(over))
        .validate()
        .expect_err("binds")
        .to_string();
    assert_eq!(
        binds,
        format!("query needs more than {MAX_BINDS} parameters")
    );
    assert!(!binds.contains(MARKER));

    let mut q = query(Filter::Cmp {
        col: FixtureColumn::Device,
        op: CmpOp::Eq,
        value: Value::Text(MARKER.into()),
    });
    q.sort = vec![
        SortKey {
            col: FixtureColumn::MeasuredAt,
            dir: Dir::Asc,
        };
        MAX_SORT_KEYS + 1
    ];
    let sort = q.validate().expect_err("sort").to_string();
    assert_eq!(sort, format!("more than {MAX_SORT_KEYS} sort fields"));
    assert!(!sort.contains(MARKER));

    q.sort.clear();
    q.limit = 0;
    let limit = q.validate().expect_err("limit").to_string();
    assert_eq!(limit, format!("limit must be between 1 and {MAX_LIMIT}"));
    assert!(!limit.contains(MARKER));
}

/// Overflow of a history equal-stamp run is not the 400 / `Invalid` path.
#[test]
fn history_run_too_long_is_not_invalid() {
    let err = QueryError::HistoryRunTooLong {
        stamp: EpochMillis::new(1_768_464_000_000),
    };
    assert!(!matches!(err, QueryError::Invalid(_)));
    assert_eq!(err.to_string(), "history run is longer than the page cap");
    assert!(!err.to_string().contains("1768464000000"));
}
