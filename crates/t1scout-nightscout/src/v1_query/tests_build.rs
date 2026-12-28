//! 135b required tests: operators, coercion, regex, `isValid`. Synthetic values only.

use t1scout_core::number::FiniteF64;
use t1scout_core::query::{
    CmpOp, Column, ColumnDef, Field, FieldMap, Filter, NoColumn, Shape, Value, ValueType,
    Visibility,
};
use t1scout_core::query::{DEFAULT_STATEMENT_BUDGET, NoExt, Query, count, search};
use t1scout_core::test_db;
use t1scout_core::time::EpochMillis;

use super::coerce::parse_float;
use super::dates::InstantSrc;
use super::error::OperatorWhere;
use super::find::{V1Collection, build, check_operators};
use super::{Method, ParseError, V1Params};

/// 2026-01-15T08:00:00Z, same instant as the core fixture clock.
pub(super) const NOW_MS: i64 = 1_768_464_000_000;
pub(super) const NOW: EpochMillis = EpochMillis::new(NOW_MS);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Col {
    Kind,
    Glucose,
    Trend,
    Device,
    IsCal,
    IsLive,
    EventType,
    EnteredBy,
    Notes,
    Carbs,
    UploaderBattery,
    Date,
    DateString,
    CreatedAt,
    NsId,
    Identifier,
}

impl Column for Col {
    fn def(self) -> ColumnDef {
        match self {
            Self::Kind => text_col("i.kind"),
            Self::Device => text_col("i.device"),
            Self::EventType => text_col("i.kind"),
            Self::EnteredBy => text_col("i.device"),
            Self::Notes => text_col("i.kind"),
            Self::NsId => text_col("i.ns_id"),
            Self::Identifier => text_col("i.identifier"),
            Self::Glucose | Self::Carbs => ColumnDef {
                sql: "i.glucose",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Trend | Self::UploaderBattery => ColumnDef {
                sql: "i.trend",
                ty: ValueType::Integer,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::IsCal => ColumnDef {
                sql: "i.is_cal",
                ty: ValueType::Bool,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::IsLive => ColumnDef {
                sql: "(i.deleted_at IS NULL)",
                ty: ValueType::Bool,
                nullable: false,
                shape: Shape::Plain,
            },
            Self::Date | Self::CreatedAt => ColumnDef {
                sql: "i.measured_at",
                ty: ValueType::Instant,
                nullable: false,
                shape: Shape::Plain,
            },
            Self::DateString => ColumnDef {
                sql: "i.date_string_at",
                ty: ValueType::Instant,
                nullable: true,
                shape: Shape::Plain,
            },
        }
    }
}

const fn text_col(sql: &'static str) -> ColumnDef {
    ColumnDef {
        sql,
        ty: ValueType::Text,
        nullable: true,
        shape: Shape::Plain,
    }
}

const ENTRIES_NAMES: &[(&str, Col)] = &[
    ("type", Col::Kind),
    ("sgv", Col::Glucose),
    ("trend", Col::Trend),
    ("device", Col::Device),
    ("is_cal", Col::IsCal),
    ("isValid", Col::IsLive),
    ("eventType", Col::EventType),
    ("enteredBy", Col::EnteredBy),
    ("notes", Col::Notes),
    ("carbs", Col::Carbs),
    ("date", Col::Date),
    ("dateString", Col::DateString),
    ("_id", Col::NsId),
    ("identifier", Col::Identifier),
];
const ENTRIES_FIELDS: FieldMap<Col> = FieldMap::new(ENTRIES_NAMES);
const ENTRIES_INSTANT: &[(&str, InstantSrc)] = &[
    ("date", InstantSrc::NsNumber),
    ("dateString", InstantSrc::NsDate),
];

const TREATMENTS_NAMES: &[(&str, Col)] = &[
    ("eventType", Col::EventType),
    ("enteredBy", Col::EnteredBy),
    ("notes", Col::Notes),
    ("carbs", Col::Carbs),
    ("created_at", Col::CreatedAt),
    ("date", Col::Date),
    ("isValid", Col::IsLive),
    ("_id", Col::NsId),
    ("identifier", Col::Identifier),
];
const TREATMENTS_FIELDS: FieldMap<Col> = FieldMap::new(TREATMENTS_NAMES);
const TREATMENTS_INSTANT: &[(&str, InstantSrc)] = &[
    ("created_at", InstantSrc::NsDate),
    ("date", InstantSrc::NsNumber),
];

const DOTTED_NAMES: &[(&str, Col)] = &[
    ("uploader.battery", Col::UploaderBattery),
    ("date", Col::Date),
    ("dateString", Col::DateString),
    ("_id", Col::NsId),
    ("identifier", Col::Identifier),
];
const DOTTED_FIELDS: FieldMap<Col> = FieldMap::new(DOTTED_NAMES);

pub(super) const ENTRIES: V1Collection<Col> = V1Collection {
    fields: &ENTRIES_FIELDS,
    slash_regex: &[],
    default_visibility: Visibility::Live,
    date_field: "date",
    date_col: Col::Date,
    date_string_field: Some("dateString"),
    id_col: Col::NsId,
    identifier_col: Some(Col::Identifier),
    instant_src: ENTRIES_INSTANT,
};

pub(super) const TREATMENTS: V1Collection<Col> = V1Collection {
    fields: &TREATMENTS_FIELDS,
    slash_regex: &["eventType", "notes", "enteredBy"],
    default_visibility: Visibility::Live,
    date_field: "created_at",
    date_col: Col::CreatedAt,
    date_string_field: None,
    id_col: Col::NsId,
    identifier_col: Some(Col::Identifier),
    instant_src: TREATMENTS_INSTANT,
};

pub(super) const ACTIVITY: V1Collection<Col> = V1Collection {
    fields: &ENTRIES_FIELDS,
    slash_regex: &[],
    default_visibility: Visibility::All,
    date_field: "date",
    date_col: Col::Date,
    date_string_field: Some("dateString"),
    id_col: Col::NsId,
    identifier_col: Some(Col::Identifier),
    instant_src: ENTRIES_INSTANT,
};

pub(super) const DOTTED: V1Collection<Col> = V1Collection {
    fields: &DOTTED_FIELDS,
    slash_regex: &[],
    default_visibility: Visibility::Live,
    date_field: "date",
    date_col: Col::Date,
    date_string_field: Some("dateString"),
    id_col: Col::NsId,
    identifier_col: Some(Col::Identifier),
    instant_src: ENTRIES_INSTANT,
};

pub(super) fn decode_find(raw: &str) -> super::qs::RawFind {
    V1Params::decode(raw)
        .expect("decode")
        .find()
        .expect("find")
        .clone()
}

fn built(raw: &str) -> (Filter<Col>, Visibility) {
    build(&decode_find(raw), &ENTRIES, Method::Read, NOW).expect("build")
}

fn built_err(raw: &str) -> ParseError {
    build(&decode_find(raw), &ENTRIES, Method::Read, NOW).expect_err("build err")
}

fn build_ok(raw: &str, collection: &V1Collection<Col>) -> Filter<Col> {
    build(&decode_find(raw), collection, Method::Read, NOW)
        .expect("build")
        .0
}

pub(super) fn text(s: &str) -> Value {
    Value::Text(s.to_owned())
}

fn real(x: f64) -> Value {
    Value::Real(FiniteF64::try_from(x).expect("finite"))
}

pub(super) fn cmp(col: Col, op: CmpOp, value: Value) -> Filter<Col> {
    Filter::Cmp { col, op, value }
}

/// 4-day window bound: `now − 345_600_000`.
pub(super) const WINDOW_MS: i64 = NOW_MS - 345_600_000;

pub(super) fn window_on(col: Col) -> Filter<Col> {
    cmp(col, CmpOp::Gte, Value::Instant(EpochMillis::new(WINDOW_MS)))
}

pub(super) fn with_window(filter: Filter<Col>, col: Col) -> Filter<Col> {
    Filter::And(vec![filter, window_on(col)])
}

#[test]
fn b1_bare_type_equality() {
    let (filter, vis) = built("find[type]=sgv");
    assert_eq!(
        filter,
        with_window(cmp(Col::Kind, CmpOp::Eq, text("sgv")), Col::Date)
    );
    assert_eq!(vis, Visibility::Live);
}

#[test]
fn b2_allowed_operators_or_and_trio_and_ne() {
    assert_eq!(
        built("find[type][$eq]=sgv").0,
        with_window(cmp(Col::Kind, CmpOp::Eq, text("sgv")), Col::Date)
    );
    assert_eq!(
        built("find[type][$ne]=sgv").0,
        with_window(cmp(Col::Kind, CmpOp::Ne, text("sgv")), Col::Date)
    );
    assert_eq!(
        built("find[sgv][$gt]=100").0,
        with_window(cmp(Col::Glucose, CmpOp::Gt, real(100.0)), Col::Date)
    );
    assert_eq!(
        built("find[sgv][$gte]=100").0,
        with_window(cmp(Col::Glucose, CmpOp::Gte, real(100.0)), Col::Date)
    );
    assert_eq!(
        built("find[sgv][$lt]=100").0,
        with_window(cmp(Col::Glucose, CmpOp::Lt, real(100.0)), Col::Date)
    );
    assert_eq!(
        built("find[sgv][$lte]=100").0,
        with_window(cmp(Col::Glucose, CmpOp::Lte, real(100.0)), Col::Date)
    );
    assert_eq!(
        built("find[sgv][$in][]=100&find[sgv][$in][]=120").0,
        with_window(
            Filter::In {
                col: Col::Glucose,
                values: vec![real(100.0), real(120.0)],
                negated: false,
            },
            Col::Date
        )
    );
    assert_eq!(
        built("find[sgv][$nin][]=100").0,
        with_window(
            Filter::In {
                col: Col::Glucose,
                values: vec![real(100.0)],
                negated: true,
            },
            Col::Date
        )
    );
    match built("find[device][$regex]=^a&find[device][$options]=i").0 {
        Filter::And(parts) => match &parts[..] {
            [Filter::Regex { col, pattern }, window] => {
                assert_eq!(*col, Col::Device);
                assert_eq!(pattern.as_str(), "(?i)^a");
                assert_eq!(window, &window_on(Col::Date));
            }
            other => panic!("expected regex and window, got {other:?}"),
        },
        other => panic!("expected regex, got {other:?}"),
    }
    assert_eq!(
        built("find[sgv][$exists]=true").0,
        with_window(
            Filter::Exists {
                col: Col::Glucose,
                exists: true,
            },
            Col::Date
        )
    );
    assert_eq!(
        built("find[$or][0][type]=sgv&find[$or][1][type]=mbg").0,
        with_window(
            Filter::Or(vec![
                cmp(Col::Kind, CmpOp::Eq, text("sgv")),
                cmp(Col::Kind, CmpOp::Eq, text("mbg")),
            ]),
            Col::Date
        )
    );
    assert_eq!(
        built("find[$and][0][enteredBy][$ne]=Trio").0,
        Filter::And(vec![
            cmp(Col::EnteredBy, CmpOp::Ne, text("Trio")),
            window_on(Col::Date),
        ])
    );
}

#[test]
fn b3_nor_and_not_are_unsupported() {
    assert_eq!(
        built_err("find[type][$nor]=x"),
        ParseError::unsupported("$nor", OperatorWhere::FieldFilter)
    );
    assert_eq!(
        built_err("find[sgv][$not][$exists]=true"),
        ParseError::unsupported("$not", OperatorWhere::FieldFilter)
    );
}

#[test]
fn b4_where_is_javascript() {
    assert_eq!(built_err("find[$where]=1"), ParseError::JavaScript);
}

#[test]
fn b5_coercion_by_column_type() {
    assert_eq!(
        built("find[sgv]=100.5").0,
        with_window(cmp(Col::Glucose, CmpOp::Eq, real(100.5)), Col::Date)
    );
    assert_eq!(
        built("find[trend][$gte]=1.5").0,
        with_window(cmp(Col::Trend, CmpOp::Gte, real(1.5)), Col::Date)
    );
    assert_eq!(
        built("find[is_cal]=TRUE").0,
        with_window(cmp(Col::IsCal, CmpOp::Eq, Value::Bool(true)), Col::Date)
    );
    assert_eq!(
        built("find[type]=5").0,
        with_window(cmp(Col::Kind, CmpOp::Eq, text("5")), Col::Date)
    );
}

#[test]
fn b6_exists_spellings_and_bare_exists() {
    let cases = [
        ("find[sgv][$exists]=true", true),
        ("find[sgv][$exists]=1", true),
        ("find[sgv][$exists]=false", false),
        ("find[sgv][$exists]=0", false),
        ("find[sgv][$exists]=maybe", true),
        ("find[sgv][$exists]=", true),
        ("find[sgv][$exists]", true),
    ];
    for (raw, exists) in cases {
        assert_eq!(
            built(raw).0,
            with_window(
                Filter::Exists {
                    col: Col::Glucose,
                    exists,
                },
                Col::Date
            ),
            "{raw}"
        );
    }
}

#[test]
fn b7_type_refused() {
    assert_eq!(built_err("find[sgv][$type]=2"), ParseError::BadValue);
}

#[test]
fn b9_dotted_modelled_and_unmodelled() {
    let filter = build_ok("find[uploader.battery][$lt]=20", &DOTTED);
    assert_eq!(
        filter,
        with_window(cmp(Col::UploaderBattery, CmpOp::Lt, real(20.0)), Col::Date)
    );
    assert_eq!(
        build(
            &decode_find("find[loop.failureReason]=x"),
            &DOTTED,
            Method::Read,
            NOW
        )
        .expect_err("unmodelled"),
        ParseError::UnknownField
    );
}

#[test]
fn b10_unsupported_operator_body_is_400_message_only() {
    let err = built_err("find[type][$nor]=x");
    let body = err.body();
    assert_eq!(body.status, 400);
    assert!(body.description.is_none());
    assert_eq!(body.message, err.to_string());
}

#[test]
fn b11_stray_quote_kept() {
    assert_eq!(
        built("find[type]=Temp%20Basal'").0,
        with_window(cmp(Col::Kind, CmpOp::Eq, text("Temp Basal'")), Col::Date)
    );
}

#[test]
fn b12_b13_f5_slash_regex_and_caps() {
    let filter = build_ok("find[eventType]=/Note/i", &TREATMENTS);
    match filter {
        Filter::And(parts) => match &parts[..] {
            [Filter::Regex { col, pattern }, window] => {
                assert_eq!(*col, Col::EventType);
                assert_eq!(pattern.as_str(), "(?i)Note");
                assert_eq!(window, &window_on(Col::CreatedAt));
            }
            other => panic!("expected regex and window, got {other:?}"),
        },
        other => panic!("expected regex, got {other:?}"),
    }

    let filter = build_ok("find[eventType][$ne]=/x/", &TREATMENTS);
    match filter {
        Filter::And(parts) => match &parts[..] {
            [Filter::Not(inner), window] => {
                match inner.as_ref() {
                    Filter::Regex { pattern, .. } => assert_eq!(pattern.as_str(), "x"),
                    other => panic!("expected regex, got {other:?}"),
                }
                assert_eq!(window, &window_on(Col::CreatedAt));
            }
            other => panic!("expected not and window, got {other:?}"),
        },
        other => panic!("expected not, got {other:?}"),
    }

    let filter = build_ok(
        "find[eventType][$in][]=/a/&find[eventType][$in][]=Note",
        &TREATMENTS,
    );
    match filter {
        Filter::And(outer) => match &outer[..] {
            [Filter::Or(parts), window] => {
                assert_eq!(parts.len(), 2);
                match &parts[0] {
                    Filter::Regex { pattern, .. } => assert_eq!(pattern.as_str(), "a"),
                    other => panic!("expected regex, got {other:?}"),
                }
                assert_eq!(parts[1], cmp(Col::EventType, CmpOp::Eq, text("Note")));
                assert_eq!(window, &window_on(Col::CreatedAt));
            }
            other => panic!("expected or and window, got {other:?}"),
        },
        other => panic!("expected or, got {other:?}"),
    }

    assert_eq!(
        build(
            &decode_find("find[eventType]=openaps://AndroidAPS"),
            &TREATMENTS,
            Method::Read,
            NOW
        )
        .expect_err("bad flags"),
        ParseError::BadRegex
    );
    assert_eq!(
        build(
            &decode_find("find[eventType]=/x/g"),
            &TREATMENTS,
            Method::Read,
            NOW
        )
        .expect_err("g flag"),
        ParseError::BadRegex
    );

    let five = "find[type][$regex]=a&find[device][$regex]=b&find[eventType][$regex]=c&find[enteredBy][$regex]=d&find[notes][$regex]=e";
    assert_eq!(
        built_err(five),
        ParseError::Invalid(t1scout_core::query::InvalidQuery::TooManyRegexes)
    );

    let mut in101 = String::from("find[sgv][$in][]=1");
    for _ in 0..100 {
        in101.push_str("&find[sgv][$in][]=1");
    }
    assert_eq!(
        built_err(&in101),
        ParseError::Invalid(t1scout_core::query::InvalidQuery::ListTooLong)
    );

    let long = format!("find[device][$regex]={}", "a".repeat(257));
    assert_eq!(
        built_err(&long),
        ParseError::Invalid(t1scout_core::query::InvalidQuery::PatternTooLong)
    );
}

#[test]
fn b14_hostile_field_unknown() {
    assert_eq!(built_err("find[a;DROP]=1"), ParseError::UnknownField);
}

#[test]
fn b15_bad_bool_and_nonfinite_numbers() {
    assert_eq!(built_err("find[is_cal]=yes"), ParseError::BadValue);
    assert_eq!(built_err("find[sgv]=1e400"), ParseError::BadValue);
    assert_eq!(built_err("find[sgv]=Infinity"), ParseError::BadValue);
}

#[test]
fn b16_mixed_operator_and_plain_key() {
    assert_eq!(
        built_err("find[sgv][$gte]=1&find[sgv][foo]=2"),
        ParseError::unsupported("foo", OperatorWhere::FieldFilter)
    );
}

#[test]
fn b18_or_non_array_and_bare_array_predicate() {
    assert_eq!(built_err("find[$or][type]=sgv"), ParseError::BadValue);
    assert_eq!(built_err("find[type][]=a"), ParseError::BadValue);
    assert_eq!(built_err("find[type][0]=a"), ParseError::BadValue);
    assert_eq!(built_err("find[sgv][$in]=100"), ParseError::BadValue);
    assert_eq!(built_err("find[sgv][$nin]=100"), ParseError::BadValue);
}

#[test]
fn f1_trio_t2_and_without_created_at() {
    let raw = "find[carbs][$exists]=true&find[$and][0][enteredBy][$ne]=Trio&find[$and][1][enteredBy][$ne]=AndroidAPS&find[$and][2][enteredBy][$ne]=openaps://AndroidAPS&find[$and][3][enteredBy][$ne]=iAPS&find[$and][4][enteredBy][$ne]=loop://iPhone";
    let (filter, vis) = built(raw);
    assert_eq!(vis, Visibility::Live);
    assert_eq!(
        filter,
        Filter::And(vec![
            Filter::And(vec![
                cmp(Col::EnteredBy, CmpOp::Ne, text("Trio")),
                cmp(Col::EnteredBy, CmpOp::Ne, text("AndroidAPS")),
                cmp(Col::EnteredBy, CmpOp::Ne, text("openaps://AndroidAPS")),
                cmp(Col::EnteredBy, CmpOp::Ne, text("iAPS")),
                cmp(Col::EnteredBy, CmpOp::Ne, text("loop://iPhone")),
            ]),
            Filter::Exists {
                col: Col::Carbs,
                exists: true,
            },
            window_on(Col::Date),
        ])
    );
}

#[test]
fn f2_or_coerces_inside_branch_visibility_stays_default() {
    let (filter, vis) = built("find[$or][0][sgv][$gte]=100&find[$or][1][isValid]=false");
    assert_eq!(vis, Visibility::Live);
    assert_eq!(
        filter,
        with_window(
            Filter::Or(vec![
                cmp(Col::Glucose, CmpOp::Gte, real(100.0)),
                cmp(Col::IsLive, CmpOp::Eq, Value::Bool(false)),
            ]),
            Col::Date
        )
    );
}

#[test]
fn f8_error_bodies_and_no_echo() {
    let query_op = built_err("find[$nor]=1");
    let query_msg = query_op.body().message;
    assert!(query_msg.contains("query"));
    assert!(!query_msg.contains("field filter"));

    let field_op = built_err("find[sgv][$nor]=1");
    assert!(field_op.body().message.contains("field filter"));

    let js = built_err("find[$where]=1");
    assert_eq!(
        js.body().message,
        "Server-side JavaScript is not allowed in database queries"
    );
    assert!(js.body().description.is_none());

    let bad_count = ParseError::BadCountRead.body();
    assert_eq!(bad_count.status, 400);
    assert_eq!(bad_count.message, "Bad count");
    assert_eq!(
        bad_count.description.as_deref(),
        Some("count must be a whole number of documents, 0 or greater")
    );

    let errs = [
        built_err("find[$nor]=1"),
        built_err("find[$where]=1"),
        built_err("find[sgv]=Infinity"),
        built_err("find[a;DROP]=token-secret-value"),
        built_err("find[device][$regex]=(?=lookahead-secret)"),
        built_err("find[$nor]=sekrit"),
    ];
    for err in errs {
        let display = err.to_string();
        let debug = format!("{err:?}");
        let body = err.body();
        for text in [&display, &debug, &body.message] {
            assert!(!text.contains("1e400"));
            assert!(!text.contains("Infinity"));
            assert!(!text.contains("token-secret-value"));
            assert!(!text.contains("lookahead-secret"));
            assert!(!text.contains("sekrit"));
        }
        if !matches!(err, ParseError::BadCountRead | ParseError::BadCountDelete) {
            assert!(body.description.is_none());
        }
    }
}

#[test]
fn f9_client_corpus_operators_except_urchin_not() {
    let queries = [
        "find[uuid]=00000000-0000-4000-8000-000000000001",
        "count=2880&find[date][$gt]=1768464000000&rr=1",
        "find[type]=sgv&find[date][$gte]=1768464000000&find[date][$lte]=1768465000000",
        "find[type]=sgv&find[date][$in][]=1768464000000&find[date][$in][]=1768464300000",
        "find[created_at][$gte]=2026-01-15T00:00:00.000Z",
        "find[_id]=e1000000120000000000ff01&count=1",
        "count=10&find[date][$gte]=1768464000000",
        "find[date][$gte]=1768464000000.0&find[date][$lt]=1768465000000.0&count=1440",
        "find[eventType]=Meal Bolus&find[created_at][$gte]=2026-01-15T00:00:00.000Z&count=1",
        "find[created_at][$gte]=2026-01-15T00:00:00.000Z&count=500",
        "count=1000&find[startDate][$lt]=2026-01-15T00:00:00.000Z",
        "find[created_at][$gte]=2025-01-01T00:00:00.000Z&find[eventType]=Profile Switch",
        "find[created_at][$gte]=2025-01-01T00:00:00.000Z&find[eventType]=Profile Switch&find[profilePlugin][$ne]=xLocalProfilePlugin&count=10000",
        "find[created_at][$gte]=2011-01-01T00:00:00.000Z&find[eventType]=Note&count=10000",
        "find[date][$gte]=1768464000000&find[date][$lte]=1768550400000&count=100000",
        "find[created_at][$lt]=2026-01-15T00:00:00.000Z&find[created_at][$gt]=2026-01-14T00:00:00.000Z&count=100&find[eventType][$eq]=Temp%20Basal'",
        "find[created_at][$gte]=2026-01-15T00:00:00.000Z&find[created_at][$lte]=2026-01-16T00:00:00.000Z&count=100000",
        "find[date][$lte]=1768464000000&count=2",
        "find[date][$gte]=1768464000000&count=2",
        "find[created_at][$lte]=2026-01-15T00:00:00.000Z&find[created_at][$gte]=2025-12-15T00:00:00.000Z&find[eventType][$regex]=Change",
        "count=1000&find[date][$gt]=1768464000000",
        "find[eventType]=Temp+Basal&count=10",
        "find[eventType]=Temp+Basal&count=10&find[created_at][$gt]=2026-01-15T00:00:00.000Z",
        "find[$or][0][uploaderBattery][$exists]=true&find[$or][1][uploader][$exists]=true&count=10",
        "find[insulin][$exists]=true&count=10",
        "find[openaps][$exists]=true",
        "find[loop.enacted][$exists]=true",
        "count=1600&find[dateString][$gte]=2026-01-15T00:00:00.000Z",
        "find[carbs][$exists]=true&find[$and][0][enteredBy][$ne]=Trio&find[$and][1][enteredBy][$ne]=AndroidAPS&find[$and][2][enteredBy][$ne]=openaps://AndroidAPS&find[$and][3][enteredBy][$ne]=iAPS&find[$and][4][enteredBy][$ne]=loop://iPhone&find[created_at][$gt]=2026-01-14T00:00:00.000Z",
        "find[eventType]=Temporary+Target&find[duration][$exists]=true&find[$and][0][enteredBy][$ne]=Trio&find[created_at][$gt]=2026-01-14T00:00:00.000Z",
        "find[id][$eq]=abc",
        "find[$or][0][id][$eq]=abc&find[$or][1][dateString][$eq]=2026-01-15T00:00:00.000Z",
        "find[created_at][$eq]=2026-01-15T00:00:00.000Z&find[eventType][$eq]=Exercise",
        "find[date][$gt]=1768464000000&count=10",
        "find[date][$gte]=1768463998500&find[date][$lte]=1768464001500&count=100",
    ];
    for query in queries {
        let find = decode_find(query);
        check_operators(&find).unwrap_or_else(|err| panic!("{query}: {err}"));
    }
    let urchin =
        decode_find("find[loop][$exists]=true&find[loop.failureReason][$not][$exists]=true");
    assert_eq!(
        check_operators(&urchin),
        Err(ParseError::unsupported("$not", OperatorWhere::FieldFilter))
    );
}

const FIXTURE_SQL: &str = "
CREATE TABLE fixture_items (id BLOB PRIMARY KEY CHECK (length(id) = 16), modified_at INTEGER, deleted_at INTEGER,
  measured_at INTEGER NOT NULL, kind TEXT, glucose REAL, trend INTEGER, device TEXT, is_cal INTEGER,
  ns_id TEXT, identifier TEXT, date_string_at INTEGER);
";

pub(super) struct FixtureTable;

impl t1scout_core::query::Table for FixtureTable {
    const TABLE: &'static str = "fixture_items";
    const FROM: &'static str = "fixture_items i";
    const ID: &'static str = "i.id";
    const DELETED_AT: &'static str = "i.deleted_at";
    const MODIFIED_AT: &'static str = "i.modified_at";
    const COLLECTION: t1scout_core::change_feed::Collection =
        t1scout_core::change_feed::Collection::Entries;

    fn select() -> &'static str {
        "id, modified_at, deleted_at, measured_at, kind, glucose, trend, device, is_cal"
    }

    fn columns() -> &'static [Self::Column] {
        &[
            Col::Kind,
            Col::Glucose,
            Col::Trend,
            Col::Device,
            Col::IsCal,
            Col::IsLive,
            Col::Date,
            Col::DateString,
            Col::NsId,
            Col::Identifier,
        ]
    }

    type Column = Col;
    type Row = FixtureRow;
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct FixtureRow {
    pub(super) id: Vec<u8>,
}

impl<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow> for FixtureRow {
    fn from_row(row: &'r sqlx::sqlite::SqliteRow) -> Result<Self, sqlx::Error> {
        use sqlx::Row;
        Ok(Self {
            id: row.try_get("id")?,
        })
    }
}

pub(super) async fn open_local_fixture() -> test_db::TestDb {
    let db = test_db::open().await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    sqlx::raw_sql(FIXTURE_SQL)
        .execute(&mut *conn)
        .await
        .expect("schema");
    // ids 1,2,5 live glucose 100, 120.5, 250; id 3 live mbg device "a"; id 7 deleted glucose 150.
    let rows: [(u8, &str, f64, &str, Option<i64>); 7] = [
        (1, "sgv", 100.0, "dev", None),
        (2, "sgv", 120.5, "dev", None),
        (3, "mbg", 99.0, "a", None),
        (4, "cal", 80.0, "dev", None),
        (5, "sgv", 250.0, "dev", None),
        (6, "other", 40.0, "dev", None),
        (7, "sgv", 150.0, "deleted", Some(1)),
    ];
    for (i, (n, kind, glucose, device, deleted)) in rows.into_iter().enumerate() {
        let mut id = [0u8; 16];
        id[15] = n;
        let at = NOW_MS.saturating_add(i64::try_from(i).unwrap_or(0).saturating_mul(60_000));
        let ns_id = format!("{n:024x}");
        sqlx::query(
            "INSERT INTO fixture_items (id, modified_at, deleted_at, measured_at, kind, glucose, trend, device, is_cal, ns_id, identifier, date_string_at)
             VALUES (?1, 1, ?2, ?3, ?4, ?5, 1, ?6, 0, ?7, NULL, ?3)",
        )
        .bind(id.as_slice())
        .bind(deleted)
        .bind(at)
        .bind(kind)
        .bind(glucose)
        .bind(device)
        .bind(ns_id)
        .execute(&mut *conn)
        .await
        .expect("insert");
    }
    drop(conn);
    db
}

pub(super) async fn count_built(
    db: &test_db::TestDb,
    raw: &str,
    collection: &V1Collection<Col>,
    method: Method,
) -> u64 {
    let (filter, visibility) = build(&decode_find(raw), collection, method, NOW).expect("build");
    let mapped = map_core_filter(filter);
    let mut conn = db.pool.acquire().await.expect("acquire");
    count::<NoExt<FixtureTable>>(&mut conn, &mapped, visibility, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("count")
}

pub(super) async fn search_built(
    db: &test_db::TestDb,
    raw: &str,
    collection: &V1Collection<Col>,
    method: Method,
) -> Vec<u8> {
    let (filter, visibility) = build(&decode_find(raw), collection, method, NOW).expect("build");
    let q = Query {
        filter: map_core_filter(filter),
        visibility,
        sort: vec![],
        limit: 100,
        skip: 0,
    };
    let mut conn = db.pool.acquire().await.expect("acquire");
    let rows = search::<NoExt<FixtureTable>>(&mut conn, &q, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("search");
    rows.into_iter()
        .map(|(row, _)| *row.id.last().unwrap_or(&0))
        .collect()
}

pub(super) async fn insert_live_at(db: &test_db::TestDb, n: u8, at: i64) {
    let mut conn = db.pool.acquire().await.expect("acquire");
    let mut id = [0u8; 16];
    id[15] = n;
    let ns_id = format!("{n:024x}");
    sqlx::query(
        "INSERT INTO fixture_items (id, modified_at, deleted_at, measured_at, kind, glucose, trend, device, is_cal, ns_id, identifier, date_string_at)
         VALUES (?1, 1, NULL, ?2, 'sgv', 110.0, 1, 'dev', 0, ?3, NULL, ?2)",
    )
    .bind(id.as_slice())
    .bind(at)
    .bind(ns_id)
    .execute(&mut *conn)
    .await
    .expect("insert old");
}

pub(super) fn map_core_filter(filter: Filter<Col>) -> Filter<Field<Col, NoColumn>> {
    match filter {
        Filter::Cmp { col, op, value } => Filter::Cmp {
            col: Field::Core(col),
            op,
            value,
        },
        Filter::In {
            col,
            values,
            negated,
        } => Filter::In {
            col: Field::Core(col),
            values,
            negated,
        },
        Filter::Regex { col, pattern } => Filter::Regex {
            col: Field::Core(col),
            pattern,
        },
        Filter::Exists { col, exists } => Filter::Exists {
            col: Field::Core(col),
            exists,
        },
        Filter::Not(inner) => Filter::Not(Box::new(map_core_filter(*inner))),
        Filter::And(children) => Filter::And(children.into_iter().map(map_core_filter).collect()),
        Filter::Or(children) => Filter::Or(children.into_iter().map(map_core_filter).collect()),
    }
}

#[tokio::test]
async fn f3_is_valid_filters_and_activity_default_all() {
    let db = open_local_fixture().await;
    assert_eq!(
        count_built(&db, "find[isValid]=false", &ENTRIES, Method::Read).await,
        1
    );
    assert_eq!(
        count_built(&db, "find[isValid]=true", &ENTRIES, Method::Read).await,
        6
    );
    assert_eq!(
        count_built(&db, "find[isValid][$ne]=false", &ENTRIES, Method::Read).await,
        6
    );
    assert_eq!(count_built(&db, "", &ACTIVITY, Method::Read).await, 7);
    db.close().await;
}

#[tokio::test]
async fn b19_is_valid_exists_false_and_and_keeps_default_visibility() {
    let db = open_local_fixture().await;
    assert_eq!(
        count_built(&db, "find[isValid][$exists]=false", &ENTRIES, Method::Read).await,
        0
    );
    let (_, vis) = built("find[$and][0][isValid]=false");
    assert_eq!(vis, Visibility::Live);
    db.close().await;
}

#[test]
fn parse_float_prefix_rules() {
    assert_eq!(parse_float("100abc"), Some(100.0));
    assert_eq!(parse_float("  12"), Some(12.0));
    assert_eq!(parse_float("\u{00A0}12"), Some(12.0));
    assert_eq!(parse_float("\u{FEFF}12"), Some(12.0));
    assert_eq!(parse_float("0x10"), Some(0.0));
    assert_eq!(parse_float("1e5x"), Some(1e5));
    assert_eq!(parse_float("1e"), Some(1.0));
    assert_eq!(parse_float(".5"), Some(0.5));
    assert_eq!(parse_float("5."), Some(5.0));
    assert_eq!(parse_float("-"), None);
    assert_eq!(parse_float("."), None);
    assert_eq!(parse_float(""), None);
    assert_eq!(parse_float("abc"), None);
    assert_eq!(parse_float("+Infinityx"), Some(f64::INFINITY));
    assert_eq!(parse_float("infinity"), None);
}

#[test]
fn echo_op_cap_and_042_full_text() {
    let thirty_three = "a".repeat(33);
    let long_err = built_err(&format!("find[sgv][$gte]=1&find[sgv][{thirty_three}]=1"));
    let long_msg = long_err.body().message;
    assert!(long_msg.contains("operator ? is not"), "{long_msg}");
    assert!(!long_msg.contains(&thirty_three));
    assert!(!long_err.to_string().contains(&thirty_three));

    for raw in ["find[$<x>]=1", "find[$é]=1"] {
        let err = built_err(raw);
        let msg = err.body().message;
        assert!(msg.contains("operator ? is not"), "{raw}: {msg}");
        assert!(!msg.contains("<x>"));
        assert!(!msg.contains('é'));
        assert!(!err.to_string().contains("<x>"));
        assert!(!err.to_string().contains('é'));
    }

    let echoed = format!("${}", "A0_.".repeat(7) + "aaa");
    assert_eq!(echoed.chars().count(), 32);
    let echoed_err = built_err(&format!("find[{echoed}]=1"));
    assert!(echoed_err.body().message.contains(&echoed));

    assert_eq!(
        built_err("find[sgv][$nor]=1").body().message,
        "Query operator $nor is not supported by the Nightscout API v1 field filter. Supported operators: $and $or (top level), $eq $ne $gt $gte $lt $lte $in $nin $regex $options $exists $type (on a field)."
    );
}
