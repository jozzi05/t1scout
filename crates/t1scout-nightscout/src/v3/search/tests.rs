//! 136.1 required tests: decode through the v3 path, filters, coercion, caps. Synthetic data only.

use t1scout_core::number::FiniteF64;
use t1scout_core::query::{
    CmpOp, Column, ColumnDef, FieldMap, Filter, Shape, Value, ValueType, Visibility,
};
use t1scout_core::time::EpochMillis;

use super::error::SearchError;
use super::filter::{check_operators, filter, packed_scan_steps, reset_packed_scan_steps};
use crate::querystring::MAX_QUERY_BYTES;
use crate::v3::params::{ParamError, V3Params};

/// 2026-01-15T08:00:00Z.
const T: i64 = 1_768_464_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EntryCol {
    Date,
    SrvModified,
    Sgv,
    Kind,
    Device,
    Identifier,
    Notes,
    App,
    Flag,
    Rssi,
}

impl Column for EntryCol {
    fn def(self) -> ColumnDef {
        match self {
            Self::Date => instant("e.date", false),
            Self::SrvModified => instant("e.srv_modified", true),
            Self::Sgv => ColumnDef {
                sql: "e.sgv",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Kind => text("e.kind"),
            Self::Device => text("e.device"),
            Self::Identifier => text("e.identifier"),
            Self::Notes => text("e.notes"),
            Self::App => text("e.app"),
            Self::Flag => ColumnDef {
                sql: "e.flag",
                ty: ValueType::Bool,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Rssi => ColumnDef {
                sql: "e.rssi",
                ty: ValueType::Integer,
                nullable: true,
                shape: Shape::Plain,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TreatCol {
    CreatedAt,
    EventType,
}

impl Column for TreatCol {
    fn def(self) -> ColumnDef {
        match self {
            Self::CreatedAt => instant("t.created_at", false),
            Self::EventType => text("t.event_type"),
        }
    }
}

fn instant(sql: &'static str, nullable: bool) -> ColumnDef {
    ColumnDef {
        sql,
        ty: ValueType::Instant,
        nullable,
        shape: Shape::Plain,
    }
}

fn text(sql: &'static str) -> ColumnDef {
    ColumnDef {
        sql,
        ty: ValueType::Text,
        nullable: true,
        shape: Shape::Plain,
    }
}

const ENTRIES: FieldMap<EntryCol> = FieldMap::new(&[
    ("date", EntryCol::Date),
    ("srvModified", EntryCol::SrvModified),
    ("sgv", EntryCol::Sgv),
    ("type", EntryCol::Kind),
    ("device", EntryCol::Device),
    ("identifier", EntryCol::Identifier),
    ("notes", EntryCol::Notes),
    ("app", EntryCol::App),
    ("flag", EntryCol::Flag),
    ("rssi", EntryCol::Rssi),
]);

const TREATMENTS: FieldMap<TreatCol> = FieldMap::new(&[
    ("created_at", TreatCol::CreatedAt),
    ("eventType", TreatCol::EventType),
]);

fn decode(raw: &str) -> V3Params {
    V3Params::decode(raw).expect("decode")
}

fn parse_entries(raw: &str) -> (Filter<EntryCol>, Visibility) {
    filter(&decode(raw), &ENTRIES).expect("filter")
}

fn parse_treatments(raw: &str) -> (Filter<TreatCol>, Visibility) {
    filter(&decode(raw), &TREATMENTS).expect("filter")
}

fn err_entries(raw: &str) -> SearchError {
    filter(&decode(raw), &ENTRIES).expect_err("filter error")
}

fn real(n: f64) -> Value {
    Value::Real(FiniteF64::try_from(n).expect("finite"))
}

fn instant_ms(ms: i64) -> Value {
    Value::Instant(EpochMillis::new(ms))
}

fn leaves<C>(filter: &Filter<C>) -> &[Filter<C>] {
    match filter {
        Filter::And(children) => children,
        _ => panic!("expected And"),
    }
}

fn packed_at_cap(unit: &str) -> String {
    let mut raw = String::from("filter_parameters=");
    while raw.len() + unit.len() < MAX_QUERY_BYTES {
        raw.push_str(unit);
    }
    raw.push('=');
    raw
}

fn packed_text_len(raw: &str) -> usize {
    decode(raw)
        .pairs()
        .iter()
        .find(|(key, _)| key == "filter_parameters")
        .map(|(_, value)| value.len())
        .unwrap_or(0)
}

fn assert_packed_scan_linear(raw: &str) {
    let params = decode(raw);
    let packed_len = packed_text_len(raw);
    reset_packed_scan_steps();
    let _ = filter(&params, &ENTRIES);
    assert!(
        packed_scan_steps() <= 4usize.saturating_mul(packed_len),
        "packed scan steps {} for {packed_len} bytes",
        packed_scan_steps()
    );
}

fn one_pair(raw: &str) -> (String, String) {
    let params = decode(raw);
    assert_eq!(params.pairs().len(), 1, "{raw}");
    params.pairs()[0].clone()
}

#[test]
fn t01_qs_vectors_through_v3_decode() {
    assert_eq!(decode("a=b").pairs(), &[("a".into(), "b".into())]);
    assert_eq!(one_pair("q=a+b"), ("q".into(), "a b".into()));
    assert_eq!(one_pair("q=a%20b"), ("q".into(), "a b".into()));
    assert_eq!(
        one_pair("sort%24desc=date"),
        ("sort$desc".into(), "date".into())
    );
    assert_eq!(one_pair("date%24gt=1"), ("date$gt".into(), "1".into()));
    assert_eq!(
        one_pair("type$in=sgv%7Cmbg"),
        ("type$in".into(), "sgv|mbg".into())
    );
    assert_eq!(
        one_pair("eventType$in=Carb+Correction|Meal%20Bolus"),
        ("eventType$in".into(), "Carb Correction|Meal Bolus".into())
    );
    assert_eq!(one_pair("%ZZ=1"), ("%ZZ".into(), "1".into()));
    assert_eq!(one_pair("a=%ZZ"), ("a".into(), "%ZZ".into()));
    assert_eq!(one_pair("a=%E0%A4%A"), ("a".into(), "%E0%A4%A".into()));
    assert_eq!(one_pair("a=%FF"), ("a".into(), "%FF".into()));
    assert_eq!(
        decode("a=1&&b=2").pairs(),
        &[("a".into(), "1".into()), ("b".into(), "2".into())]
    );
    assert_eq!(decode("a=1&").pairs(), &[("a".into(), "1".into())]);
    assert!(decode("=5").pairs().is_empty());
    assert_eq!(one_pair("type"), ("type".into(), String::new()));
    assert_eq!(one_pair("sgv[$gte]=1"), ("sgv[$gte]".into(), "1".into()));
    assert_eq!(one_pair("a%3Db=c"), ("a=b".into(), "c".into()));
    assert_eq!(one_pair("a[x=1]=2"), ("a[x=1]".into(), "2".into()));
    assert_eq!(
        one_pair("find[sgv][$gte]=100"),
        ("find[sgv][$gte]".into(), "100".into())
    );
    assert_eq!(
        decode("find[type]=a&find[type]=b").pairs(),
        &[
            ("find[type]".into(), "a".into()),
            ("find[type]".into(), "b".into())
        ]
    );
    assert!(decode("token=x").pairs().is_empty());
    assert!(decode("secret=x").pairs().is_empty());
    assert!(decode("token=a&token=b").pairs().is_empty());
    assert!(decode("secret=a&secret=b").pairs().is_empty());

    let too_long = format!("token=sekrit&{}", "a".repeat(MAX_QUERY_BYTES));
    let err = V3Params::decode(&too_long).expect_err("too long");
    assert_eq!(err, ParamError::QueryTooLong);
    let display = err.to_string();
    assert!(!display.contains("sekrit"));
    assert!(!display.contains(&too_long));

    let thousand = (0..1000)
        .map(|i| format!("k{i}=1"))
        .collect::<Vec<_>>()
        .join("&");
    assert_eq!(decode(&thousand).pairs().len(), 1000);

    let thousand_one = (0..1001)
        .map(|i| format!("k{i}=1"))
        .collect::<Vec<_>>()
        .join("&");
    assert_eq!(
        V3Params::decode(&thousand_one),
        Err(ParamError::TooManyParams)
    );

    let empty_keys = (0..1001)
        .map(|i| if i % 2 == 0 { "=5" } else { "token=" })
        .collect::<Vec<_>>()
        .join("&");
    assert_eq!(
        V3Params::decode(&empty_keys),
        Err(ParamError::TooManyParams)
    );

    assert_eq!(
        decode("count=1&count=2").pairs(),
        &[("count".into(), "1".into()), ("count".into(), "2".into())]
    );
    assert_eq!(
        one_pair("find%5Bdate%5D%5B%24gte%5D=1"),
        ("find[date][$gte]".into(), "1".into())
    );
    assert_eq!(
        one_pair("a=Temp%20Basal%"),
        ("a".into(), "Temp%20Basal%".into())
    );
    assert_eq!(one_pair("sgv=a]=b"), ("sgv=a]".into(), "b".into()));
}

/// v3-search-002: `now` is dropped after decode and is not a filter.
#[test]
fn t02_now_is_dropped_after_v3_decode() {
    let params = decode("now=1&sgv=100");
    assert_eq!(params.pairs(), &[("sgv".into(), "100".into())]);
    let (tree, vis) = parse_entries("now=1&sgv=100");
    assert_eq!(vis, Visibility::Live);
    assert_eq!(
        leaves(&tree),
        &[Filter::Cmp {
            col: EntryCol::Sgv,
            op: CmpOp::Eq,
            value: real(100.0),
        }]
    );
}

/// v3-search-002: `token` is dropped at decode, has no effect, and is not echoed.
#[test]
fn t03_token_is_gone_and_not_in_display_or_debug() {
    let params = decode("token=HOSTILE_MARKER_xyz");
    assert!(params.pairs().is_empty());
    let debug = format!("{params:?}");
    assert!(!debug.contains("HOSTILE_MARKER_xyz"));
    let err = V3Params::decode(&format!(
        "token=HOSTILE_MARKER_xyz&{}",
        "a".repeat(MAX_QUERY_BYTES)
    ))
    .expect_err("too long");
    assert!(!err.to_string().contains("HOSTILE_MARKER_xyz"));
    assert!(!format!("{err:?}").contains("HOSTILE_MARKER_xyz"));
}

#[test]
fn t04_identical_raw_filter_key_is_duplicate() {
    let err = err_entries("type=a&type=b");
    assert_eq!(err, SearchError::Duplicate);
    assert_eq!(err.to_string(), "duplicate query parameter");
}

#[test]
fn t05_same_field_and_op_later_raw_key_wins() {
    let (tree, _) = parse_entries("type=a&type$eq=b");
    assert_eq!(
        leaves(&tree),
        &[Filter::Cmp {
            col: EntryCol::Kind,
            op: CmpOp::Eq,
            value: Value::Text("b".into()),
        }]
    );
}

#[test]
fn t06_operator_suffix_leftover_still_same_field_op() {
    let (tree, _) = parse_entries("sgv$gte1=5&sgv$gte=6");
    assert_eq!(
        leaves(&tree),
        &[Filter::Cmp {
            col: EntryCol::Sgv,
            op: CmpOp::Gte,
            value: real(6.0),
        }]
    );
}

/// v3-search-014: repeated `filter_parameters` apply both packs.
#[test]
fn t07_repeated_filter_parameters_apply_both_packs() {
    let (tree, _) = parse_entries("filter_parameters=type$eq=sgv&filter_parameters=sgv$gte=100");
    assert_eq!(
        leaves(&tree),
        &[
            Filter::Cmp {
                col: EntryCol::Kind,
                op: CmpOp::Eq,
                value: Value::Text("sgv".into()),
            },
            Filter::Cmp {
                col: EntryCol::Sgv,
                op: CmpOp::Gte,
                value: real(100.0),
            },
        ]
    );
}

/// v3-search-014: a packed `filter_parameters` key overwrites a direct key of the same field and operator.
#[test]
fn t08_packed_key_overwrites_direct_key() {
    let (tree, _) = parse_entries("type=sgv&filter_parameters=type$eq=mbg");
    assert_eq!(
        leaves(&tree),
        &[Filter::Cmp {
            col: EntryCol::Kind,
            op: CmpOp::Eq,
            value: Value::Text("mbg".into()),
        }]
    );
}

/// v3-search-002: `token` and `now` produce no filter leaves.
#[test]
fn t09_reserved_keys_produce_no_leaves() {
    let (tree, vis) = parse_entries("token=abc&now=1&sgv=100");
    assert_eq!(vis, Visibility::Live);
    assert_eq!(
        leaves(&tree),
        &[Filter::Cmp {
            col: EntryCol::Sgv,
            op: CmpOp::Eq,
            value: real(100.0),
        }]
    );
}

/// v3-search-002: reserved keys `token`, `now`, `sort`, `sort$desc`, `limit`, `skip` and `fields` are not filters.
#[test]
fn v3_search_002_reserved_keys_are_not_filters() {
    let (tree, vis) = parse_entries("token=x&now=1&sort=date&limit=1&skip=1&fields=sgv&sgv=100");
    assert_eq!(vis, Visibility::Live);
    assert_eq!(
        leaves(&tree),
        &[Filter::Cmp {
            col: EntryCol::Sgv,
            op: CmpOp::Eq,
            value: real(100.0),
        }]
    );
    let (tree_desc, vis_desc) =
        parse_entries("token=x&now=1&sort$desc=date&limit=1&skip=1&fields=sgv&sgv=100");
    assert_eq!(vis_desc, Visibility::Live);
    assert_eq!(
        leaves(&tree_desc),
        &[Filter::Cmp {
            col: EntryCol::Sgv,
            op: CmpOp::Eq,
            value: real(100.0),
        }]
    );
}

/// v3-search-003: an empty query adds no time window (parser half; the endpoint half is #151).
#[test]
fn t10_empty_query_is_and_empty_live() {
    let (tree, vis) = parse_entries("");
    assert_eq!(tree, Filter::And(vec![]));
    assert_eq!(vis, Visibility::Live);
}

/// v3-search-010: the last `$<letters>` suffix is the operator; no suffix means `eq`.
#[test]
fn t11_operator_split_unanchored_suffix() {
    let (eq, _) = parse_entries("sgv=100");
    assert_eq!(
        leaves(&eq),
        &[Filter::Cmp {
            col: EntryCol::Sgv,
            op: CmpOp::Eq,
            value: real(100.0),
        }]
    );
    let (gte, _) = parse_entries("sgv$gte=100");
    assert_eq!(
        leaves(&gte),
        &[Filter::Cmp {
            col: EntryCol::Sgv,
            op: CmpOp::Gte,
            value: real(100.0),
        }]
    );
    let (left, _) = parse_entries("sgv$gte1=5");
    assert_eq!(
        leaves(&left),
        &[Filter::Cmp {
            col: EntryCol::Sgv,
            op: CmpOp::Gte,
            value: real(5.0),
        }]
    );
    let (dot, _) = parse_entries("sgv$gte.x=5");
    assert_eq!(
        leaves(&dot),
        &[Filter::Cmp {
            col: EntryCol::Sgv,
            op: CmpOp::Gte,
            value: real(5.0),
        }]
    );
    assert_eq!(
        err_entries("a$1=5").to_string(),
        "unknown or unsupported field"
    );
    assert_eq!(
        err_entries("sgv$=1").to_string(),
        "unknown or unsupported field"
    );
    assert_eq!(
        err_entries("foo$bar$gte=1").to_string(),
        "unknown or unsupported field"
    );
}

/// v3-search-011: each listed operator is accepted; any other letters answer 400 `Unsupported filter operator <op>`.
#[test]
fn t12_each_operator_and_unsupported_messages() {
    let (eq, _) = parse_entries("sgv$eq=1");
    assert!(matches!(leaves(&eq)[0], Filter::Cmp { op: CmpOp::Eq, .. }));
    let (ne, _) = parse_entries("sgv$ne=1");
    assert!(matches!(leaves(&ne)[0], Filter::Cmp { op: CmpOp::Ne, .. }));
    let (gt, _) = parse_entries("sgv$gt=1");
    assert!(matches!(leaves(&gt)[0], Filter::Cmp { op: CmpOp::Gt, .. }));
    let (gte, _) = parse_entries("sgv$gte=1");
    assert!(matches!(
        leaves(&gte)[0],
        Filter::Cmp { op: CmpOp::Gte, .. }
    ));
    let (lt, _) = parse_entries("sgv$lt=1");
    assert!(matches!(leaves(&lt)[0], Filter::Cmp { op: CmpOp::Lt, .. }));
    let (lte, _) = parse_entries("sgv$lte=1");
    assert!(matches!(
        leaves(&lte)[0],
        Filter::Cmp { op: CmpOp::Lte, .. }
    ));
    let (inn, _) = parse_entries("type$in=sgv|mbg");
    assert_eq!(
        leaves(&inn),
        &[Filter::In {
            col: EntryCol::Kind,
            values: vec![Value::Text("sgv".into()), Value::Text("mbg".into())],
            negated: false,
        }]
    );
    let (nin, _) = parse_entries("type$nin=sgv|mbg");
    assert_eq!(
        leaves(&nin),
        &[Filter::In {
            col: EntryCol::Kind,
            values: vec![Value::Text("sgv".into()), Value::Text("mbg".into())],
            negated: true,
        }]
    );
    let (re, _) = parse_entries("device$re=pump");
    assert!(matches!(
        &leaves(&re)[0],
        Filter::Regex {
            col: EntryCol::Device,
            ..
        }
    ));
    assert_eq!(
        err_entries("sgv$like=1").to_string(),
        "Unsupported filter operator like"
    );
    assert_eq!(
        err_entries("$where=1").to_string(),
        "Unsupported filter operator where"
    );
    assert_eq!(
        err_entries("sgv$EQ=1").to_string(),
        "Unsupported filter operator EQ"
    );
    let long = format!("sgv${}=1", "a".repeat(33));
    assert_eq!(
        err_entries(&long).to_string(),
        "Unsupported filter operator"
    );
}

/// v3-search-012: unknown and dotted field names answer 400 (t1scout difference: search.md KD; Nightscout uses the name as given).
#[test]
fn t13_unknown_and_hostile_fields_are_static_400() {
    let carbs = err_entries("carbs=1");
    assert_eq!(carbs.to_string(), "unknown or unsupported field");
    assert!(!carbs.to_string().contains("carbs"));
    let dotted = err_entries("boluscalc.carbs=1");
    assert_eq!(dotted.to_string(), "unknown or unsupported field");
    assert!(!dotted.to_string().contains("carbs"));
    let drop = err_entries("a;DROP=1");
    assert_eq!(drop.to_string(), "unknown or unsupported field");
    assert!(!drop.to_string().contains("DROP"));
    let json = err_entries("json_extract(x)=1");
    assert_eq!(json.to_string(), "unknown or unsupported field");
    assert!(!json.to_string().contains("json_extract"));
}

/// v3-search-013: filters combine with AND; several operators on one field combine on that field.
#[test]
fn t14_filters_and_together_and_packed_same_op_later_wins() {
    let (tree, vis) = parse_entries(&format!("date$gte={T}&date$lt={}", T + 1));
    assert_eq!(vis, Visibility::Live);
    assert_eq!(
        leaves(&tree),
        &[
            Filter::Cmp {
                col: EntryCol::Date,
                op: CmpOp::Gte,
                value: instant_ms(T),
            },
            Filter::Cmp {
                col: EntryCol::Date,
                op: CmpOp::Lt,
                value: instant_ms(T + 1),
            },
        ]
    );
    let (later, _) = parse_entries("filter_parameters=sgv$gte=1&filter_parameters=sgv$gte=2");
    assert_eq!(
        leaves(&later),
        &[Filter::Cmp {
            col: EntryCol::Sgv,
            op: CmpOp::Gte,
            value: real(2.0),
        }]
    );
}

/// v3-search-014: `filter_parameters` splits on whitespace-preceded `field$op=` with a known operator; a text without such a start is one filter.
#[test]
fn t15_filter_parameters_rules_and_query_cap_boundary() {
    let (two, _) = parse_entries("filter_parameters=type$eq=sgv sgv$gte=100");
    assert_eq!(leaves(&two).len(), 2);
    let (dropped, _) = parse_entries("filter_parameters=type=sgv sgv$gte=100");
    assert_eq!(
        leaves(&dropped),
        &[Filter::Cmp {
            col: EntryCol::Sgv,
            op: CmpOp::Gte,
            value: real(100.0),
        }]
    );
    let (glued, _) = parse_entries("filter_parameters=type$eq=sgv sgv$like=1");
    assert_eq!(
        leaves(&glued),
        &[Filter::Cmp {
            col: EntryCol::Kind,
            op: CmpOp::Eq,
            value: Value::Text("sgv sgv$like=1".into()),
        }]
    );
    let (missing, _) = parse_entries("filter_parameters=type");
    assert_eq!(
        leaves(&missing),
        &[Filter::Exists {
            col: EntryCol::Kind,
            exists: false,
        }]
    );
    let (ne, _) = parse_entries("filter_parameters=type$ne");
    assert_eq!(
        leaves(&ne),
        &[Filter::Exists {
            col: EntryCol::Kind,
            exists: true,
        }]
    );
    assert_eq!(
        err_entries("filter_parameters=sgv$gte").to_string(),
        "value does not match the field's type"
    );

    let (meal, _) = parse_entries("filter_parameters=type$eq=Meal+Bolus+sgv$gte=100");
    assert_eq!(
        leaves(&meal),
        &[
            Filter::Cmp {
                col: EntryCol::Kind,
                op: CmpOp::Eq,
                value: Value::Text("Meal Bolus".into()),
            },
            Filter::Cmp {
                col: EntryCol::Sgv,
                op: CmpOp::Gte,
                value: real(100.0),
            },
        ]
    );

    assert_eq!(
        err_entries("filter_parameters=+sgv=100"),
        SearchError::UnknownField
    );
    let (trailing, _) = parse_entries("filter_parameters=type=sgv+");
    assert_eq!(
        leaves(&trailing),
        &[Filter::Cmp {
            col: EntryCol::Kind,
            op: CmpOp::Eq,
            value: Value::Text("sgv ".into()),
        }]
    );

    // UNVERIFIED vs Nightscout: empty packed text is no filter.
    let (empty_packed, empty_vis) = parse_entries("filter_parameters=");
    assert_eq!(empty_packed, Filter::And(vec![]));
    assert_eq!(empty_vis, Visibility::Live);
    let (ws_packed, _) = parse_entries("filter_parameters=+");
    assert_eq!(ws_packed, Filter::And(vec![]));

    let mut under = String::from("filter_parameters=");
    while under.len() + 2 <= MAX_QUERY_BYTES.saturating_sub(1) {
        under.push_str("a ");
    }
    while under.len() < MAX_QUERY_BYTES.saturating_sub(1) {
        under.push('a');
    }
    assert_eq!(under.len(), MAX_QUERY_BYTES - 1);
    let under_err = filter(&decode(&under), &ENTRIES).expect_err("unknown packed field");
    assert_eq!(under_err, SearchError::UnknownField);
    assert_packed_scan_linear(&under);

    let exact = format!("{under}a");
    assert_eq!(exact.len(), MAX_QUERY_BYTES);
    assert!(V3Params::decode(&exact).is_ok());

    let over = format!("{exact}a");
    assert_eq!(over.len(), MAX_QUERY_BYTES + 1);
    assert_eq!(V3Params::decode(&over), Err(ParamError::QueryTooLong));

    let packed = format!(
        "filter_parameters={}",
        "a ".repeat((MAX_QUERY_BYTES - "filter_parameters=".len()) / 2)
    );
    assert!(packed.len() <= MAX_QUERY_BYTES);
    assert_eq!(err_entries(&packed), SearchError::UnknownField);
    assert_packed_scan_linear(&packed);

    let worst_a = packed_at_cap("a+");
    assert!(worst_a.len() <= MAX_QUERY_BYTES);
    assert!(worst_a.ends_with('='));
    assert_eq!(err_entries(&worst_a), SearchError::UnknownField);
    assert_packed_scan_linear(&worst_a);

    let worst_dollar = packed_at_cap("$1+");
    assert!(worst_dollar.len() <= MAX_QUERY_BYTES);
    assert!(worst_dollar.ends_with('='));
    assert_eq!(err_entries(&worst_dollar), SearchError::UnknownField);
    assert_packed_scan_linear(&worst_dollar);
}

/// v3-search-020: a numeric string on a numeric column becomes a number; text `identifier=123` stays the string `"123"` (search.md KD).
/// v3-search-021: `true` / `false` become booleans.
/// v3-search-022: a single-quoted value loses the quotes and stays a string (`identifier='123'` → `"123"`); a quoted numeric on a numeric column answers 400 (search.md KD).
/// v3-search-025: `in` lists are split on `|`; on a numeric column the items match numbers (search.md KD).
#[test]
fn t16_typed_coercion_quotes_in_and_re() {
    assert_eq!(
        leaves(&parse_entries("sgv=100").0)[0],
        Filter::Cmp {
            col: EntryCol::Sgv,
            op: CmpOp::Eq,
            value: real(100.0),
        }
    );
    assert_eq!(
        leaves(&parse_entries("sgv=1e2").0)[0],
        Filter::Cmp {
            col: EntryCol::Sgv,
            op: CmpOp::Eq,
            value: real(100.0),
        }
    );
    assert_eq!(
        leaves(&parse_entries("sgv=%20100").0)[0],
        Filter::Cmp {
            col: EntryCol::Sgv,
            op: CmpOp::Eq,
            value: real(100.0),
        }
    );
    assert_eq!(err_entries("sgv=0x10"), SearchError::ValueType);
    assert_eq!(err_entries("sgv=1e400"), SearchError::ValueType);
    assert_eq!(err_entries("sgv='100'"), SearchError::ValueType);
    assert_eq!(err_entries("sgv=abc"), SearchError::ValueType);

    assert_eq!(
        leaves(&parse_entries("flag=true").0)[0],
        Filter::Cmp {
            col: EntryCol::Flag,
            op: CmpOp::Eq,
            value: Value::Bool(true),
        }
    );
    assert_eq!(
        leaves(&parse_entries("flag=false").0)[0],
        Filter::Cmp {
            col: EntryCol::Flag,
            op: CmpOp::Eq,
            value: Value::Bool(false),
        }
    );
    assert_eq!(err_entries("flag=TRUE"), SearchError::ValueType);

    assert_eq!(
        leaves(&parse_entries("identifier=123").0)[0],
        Filter::Cmp {
            col: EntryCol::Identifier,
            op: CmpOp::Eq,
            value: Value::Text("123".into()),
        }
    );
    assert_eq!(
        leaves(&parse_entries("identifier='123'").0)[0],
        Filter::Cmp {
            col: EntryCol::Identifier,
            op: CmpOp::Eq,
            value: Value::Text("123".into()),
        }
    );
    assert_eq!(
        leaves(&parse_entries("type$in='a'|'b'").0)[0],
        Filter::In {
            col: EntryCol::Kind,
            values: vec![Value::Text("a'".into()), Value::Text("'b".into())],
            negated: false,
        }
    );
    assert_eq!(
        leaves(&parse_entries("sgv$in=100|120").0)[0],
        Filter::In {
            col: EntryCol::Sgv,
            values: vec![real(100.0), real(120.0)],
            negated: false,
        }
    );
    assert_eq!(err_entries("sgv$in=100|x"), SearchError::ValueType);
    let too_many = format!(
        "sgv$in={}",
        (0..101)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join("|")
    );
    assert_eq!(err_entries(&too_many), SearchError::ListTooLong);

    assert!(matches!(
        &leaves(&parse_entries("device$re=pump").0)[0],
        Filter::Regex {
            col: EntryCol::Device,
            ..
        }
    ));
    assert_eq!(err_entries("sgv$re=1"), SearchError::Operator);

    assert_eq!(
        leaves(&parse_entries("rssi=5").0)[0],
        Filter::Cmp {
            col: EntryCol::Rssi,
            op: CmpOp::Eq,
            value: Value::Int(5),
        }
    );
    assert_eq!(err_entries("rssi=5.5"), SearchError::ValueType);
    assert_eq!(
        leaves(&parse_entries("rssi=1e2").0)[0],
        Filter::Cmp {
            col: EntryCol::Rssi,
            op: CmpOp::Eq,
            value: Value::Int(100),
        }
    );
    assert_eq!(
        err_entries("rssi=9223372036854775808"),
        SearchError::ValueType
    );
    assert_eq!(
        leaves(&parse_entries("rssi=-9223372036854775808").0)[0],
        Filter::Cmp {
            col: EntryCol::Rssi,
            op: CmpOp::Eq,
            value: Value::Int(i64::MIN),
        }
    );
    assert_eq!(err_entries("rssi='5'"), SearchError::ValueType);
    assert_eq!(
        leaves(&parse_entries("rssi$in=5|6").0)[0],
        Filter::In {
            col: EntryCol::Rssi,
            values: vec![Value::Int(5), Value::Int(6)],
            negated: false,
        }
    );
}

/// v3-search-023: an RFC 2822 `date` value parses to epoch milliseconds (KD-5, KD-75).
#[test]
fn v3_search_date_rfc2822() {
    assert_eq!(
        leaves(&parse_entries("date$gt=Thu, 15 Jan 2026 08:00:00 GMT").0)[0],
        Filter::Cmp {
            col: EntryCol::Date,
            op: CmpOp::Gt,
            value: instant_ms(T),
        }
    );
}

/// v3-search-023: `date` and `srvModified` ISO strings and Unix seconds become epoch milliseconds; an unparsable Instant operand answers 400 (search.md KD).
/// v3-search-024: `created_at$gt=2026-01-15T10:00:00+02:00` becomes the instant `2026-01-15T08:00:00Z` (search.md KD: compared as an instant).
#[test]
fn t17_instant_parse_fallback_fraction_and_space_offset() {
    assert_eq!(
        leaves(&parse_entries("date$gt=2026-01-15T08:00:00Z").0)[0],
        Filter::Cmp {
            col: EntryCol::Date,
            op: CmpOp::Gt,
            value: instant_ms(T),
        }
    );
    assert_eq!(
        leaves(&parse_entries("date$gt=1768464000").0)[0],
        Filter::Cmp {
            col: EntryCol::Date,
            op: CmpOp::Gt,
            value: instant_ms(T),
        }
    );
    assert_eq!(
        leaves(&parse_entries("date$gt=0").0)[0],
        Filter::Cmp {
            col: EntryCol::Date,
            op: CmpOp::Gt,
            value: instant_ms(0),
        }
    );
    assert_eq!(
        leaves(&parse_entries("srvModified$gte=1000").0)[0],
        Filter::Cmp {
            col: EntryCol::SrvModified,
            op: CmpOp::Gte,
            value: instant_ms(1000),
        }
    );
    assert_eq!(
        leaves(&parse_entries("date$gt=-1").0)[0],
        Filter::Cmp {
            col: EntryCol::Date,
            op: CmpOp::Gt,
            value: instant_ms(-1),
        }
    );
    assert_eq!(
        leaves(&parse_entries("date$gte=1000.5").0)[0],
        Filter::Cmp {
            col: EntryCol::Date,
            op: CmpOp::Gte,
            value: instant_ms(1001),
        }
    );
    assert_eq!(
        leaves(&parse_entries("date$lte=1000.5").0)[0],
        Filter::Cmp {
            col: EntryCol::Date,
            op: CmpOp::Lte,
            value: instant_ms(1000),
        }
    );
    let (ne, vis) = parse_entries("date$ne=1000.5");
    assert_eq!(ne, Filter::And(vec![]));
    assert_eq!(vis, Visibility::Live);
    assert_eq!(err_entries("date$gt=nope"), SearchError::ValueType);
    assert_eq!(
        leaves(&parse_treatments("created_at$gt=2026-01-15T10:00:00+02:00").0)[0],
        Filter::Cmp {
            col: TreatCol::CreatedAt,
            op: CmpOp::Gt,
            value: instant_ms(T),
        }
    );
    assert_eq!(
        leaves(&parse_entries("date$gt=2026-01-15T08:00:00%2002:00").0)[0],
        Filter::Cmp {
            col: EntryCol::Date,
            op: CmpOp::Gt,
            value: instant_ms(T - 7_200_000),
        }
    );
    assert_eq!(
        leaves(&parse_entries("date$gt=2026-01-15T08:00:00+02:00").0)[0],
        Filter::Cmp {
            col: EntryCol::Date,
            op: CmpOp::Gt,
            value: instant_ms(T - 7_200_000),
        }
    );
    assert_eq!(
        leaves(&parse_entries("date$gt='2026-01-15T08:00:00Z'").0)[0],
        Filter::Cmp {
            col: EntryCol::Date,
            op: CmpOp::Gt,
            value: instant_ms(T),
        }
    );
}

/// v3-search-013: a user `isValid` filter is ignored; search stays live-only (search.md KD).
#[test]
fn t18_isvalid_is_ignored_after_operator_check() {
    let (tree, vis) = parse_entries("isValid=false");
    assert_eq!(tree, Filter::And(vec![]));
    assert_eq!(vis, Visibility::Live);
    assert_eq!(
        err_entries("isValid$foo=1").to_string(),
        "Unsupported filter operator foo"
    );
}

#[test]
fn t19_filter_caps_and_bad_regex() {
    let thirty_three = [
        "date$eq=1",
        "date$ne=1",
        "date$gt=1",
        "date$gte=1",
        "date$lt=1",
        "date$lte=1",
        "date$in=1",
        "sgv$eq=1",
        "sgv$ne=1",
        "sgv$gt=1",
        "sgv$gte=1",
        "sgv$lt=1",
        "sgv$lte=1",
        "sgv$in=1",
        "type$eq=a",
        "type$ne=a",
        "type$in=a",
        "type$nin=a",
        "device$eq=a",
        "device$ne=a",
        "device$in=a",
        "device$nin=a",
        "identifier$eq=a",
        "identifier$ne=a",
        "identifier$in=a",
        "identifier$nin=a",
        "notes$eq=a",
        "notes$ne=a",
        "notes$in=a",
        "notes$nin=a",
        "app$eq=a",
        "app$ne=a",
        "app$in=a",
    ]
    .join("&");
    assert_eq!(err_entries(&thirty_three), SearchError::TooManyLeaves);

    let thirty_two_then_omit = [
        "date$eq=1",
        "date$ne=1000.5",
        "date$gt=1",
        "date$gte=1",
        "date$lt=1",
        "date$lte=1",
        "date$in=1",
        "sgv$eq=1",
        "sgv$ne=1",
        "sgv$gt=1",
        "sgv$gte=1",
        "sgv$lt=1",
        "sgv$lte=1",
        "sgv$in=1",
        "type$eq=a",
        "type$ne=a",
        "type$in=a",
        "type$nin=a",
        "device$eq=a",
        "device$ne=a",
        "device$in=a",
        "device$nin=a",
        "identifier$eq=a",
        "identifier$ne=a",
        "identifier$in=a",
        "identifier$nin=a",
        "notes$eq=a",
        "notes$ne=a",
        "notes$in=a",
        "notes$nin=a",
        "app$eq=a",
        "app$ne=a",
        "app$in=a",
    ]
    .join("&");
    let (capped, vis) = parse_entries(&thirty_two_then_omit);
    assert_eq!(vis, Visibility::Live);
    assert_eq!(leaves(&capped).len(), 32);

    assert_eq!(
        err_entries("type$re=a&device$re=b&identifier$re=c&notes$re=d&app$re=e"),
        SearchError::TooManyRegexes
    );
    let long = format!("device$re={}", "a".repeat(257));
    assert_eq!(err_entries(&long), SearchError::PatternTooLong);
    assert_eq!(err_entries("device$re=("), SearchError::Pattern);
    assert_eq!(err_entries("device$re=a*%2B"), SearchError::Pattern);
}

#[test]
fn t20_check_operators_runs_before_unknown_field() {
    let params = decode("carbs=1&sgv$like=1");
    let alone = check_operators(&params).expect_err("operator");
    assert_eq!(alone.to_string(), "Unsupported filter operator like");
    let wrapped = filter(&params, &ENTRIES).expect_err("operator");
    assert_eq!(wrapped.to_string(), "Unsupported filter operator like");
}

#[test]
fn t21_hostile_display_does_not_echo_marker() {
    let unknown = err_entries("HOSTILE_MARKER_xyz=1");
    assert!(!unknown.to_string().contains("HOSTILE_MARKER_xyz"));
    let bad = err_entries("sgv=HOSTILE_MARKER_xyz");
    assert!(!bad.to_string().contains("HOSTILE_MARKER_xyz"));
    let over = format!("sgv=HOSTILE_MARKER_xyz&{}", "a".repeat(MAX_QUERY_BYTES));
    let too_long = V3Params::decode(&over).expect_err("too long");
    assert!(!too_long.to_string().contains("HOSTILE_MARKER_xyz"));
}

#[test]
fn t22_client_corpus_filter_stage_parses() {
    let (a3, a3_vis) = parse_entries(&format!("date$gt={T}"));
    assert_eq!(a3_vis, Visibility::Live);
    assert_eq!(leaves(&a3).len(), 1);

    let (a5, a5_vis) = parse_treatments("created_at$gt=2026-01-15T08:00:00.000Z");
    assert_eq!(a5_vis, Visibility::Live);
    assert_eq!(leaves(&a5).len(), 1);

    let (empty, empty_vis) = parse_entries("");
    assert_eq!(empty_vis, Visibility::Live);
    assert_eq!(leaves(&empty).len(), 0);

    let (a14, a14_vis) = parse_entries("type=sgv");
    assert_eq!(a14_vis, Visibility::Live);
    assert_eq!(leaves(&a14).len(), 1);

    let (n4, n4_vis) = parse_entries(&format!("date$gte={T}&type$in=sgv|mbg"));
    assert_eq!(n4_vis, Visibility::Live);
    assert_eq!(leaves(&n4).len(), 2);

    let (n7, n7_vis) = parse_entries(&format!("date$gte={T}&date$lt={}&type$in=sgv|mbg", T + 1));
    assert_eq!(n7_vis, Visibility::Live);
    assert_eq!(leaves(&n7).len(), 3);

    let (n10, n10_vis) =
        parse_treatments("eventType$eq=Site Change&created_at$gte=2026-01-15T08:00:00.000Z");
    assert_eq!(n10_vis, Visibility::Live);
    assert_eq!(leaves(&n10).len(), 2);

    let (n12, n12_vis) = parse_treatments(
        "created_at$gte=2026-01-15T08:00:00.000Z&eventType$in=Carb Correction|Meal Bolus|Correction Bolus|Bolus Wizard",
    );
    assert_eq!(n12_vis, Visibility::Live);
    assert_eq!(leaves(&n12).len(), 2);
}

#[test]
fn from_invalid_query_delete_rows_maps_to_delete_rows() {
    let err = SearchError::from(t1scout_core::query::InvalidQuery::DeleteRows);
    assert_eq!(err, SearchError::DeleteRows);
    assert_eq!(err.to_string(), "delete chunk must be between 1 and 5000");
    assert_eq!(
        err.to_string(),
        t1scout_core::query::InvalidQuery::DeleteRows.to_string()
    );
}

#[test]
fn v3_search_ids_all_have_tests() {
    const SPEC: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/api/v3/search.md"
    ));
    const TESTS: &str = concat!(include_str!("tests.rs"), include_str!("tests_query.rs"));
    let mut ids = Vec::new();
    for line in SPEC.lines() {
        let Some(rest) = line.strip_prefix("| v3-search-") else {
            continue;
        };
        let Some((num, _)) = rest.split_once(' ') else {
            continue;
        };
        ids.push(format!("v3-search-{num}"));
    }
    assert!(
        ids.len() >= 22,
        "expected at least 22 v3-search IDs in search.md, found {}",
        ids.len()
    );
    for id in &ids {
        if id == "v3-search-001" || id == "v3-search-050" || id == "v3-search-051" {
            continue;
        }
        let label = format!("/// {id}:");
        assert!(
            TESTS.contains(&label),
            "{id} has no `/// {id}:` label in the v3 search tests"
        );
    }
}
