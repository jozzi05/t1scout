//! 135c2 required tests: window, `_id` rewrite, falsy dates, fixture e2e. Synthetic values only.

use t1scout_core::query::{CmpOp, Filter, InvalidQuery, Value, Visibility};
use t1scout_core::time::EpochMillis;

use super::count::resolve;
use super::error::OperatorWhere;
use super::find::build;
use super::qs::RawNode;
use super::tests_build::{
    Col, ENTRIES, NOW, NOW_MS, TREATMENTS, WINDOW_MS, cmp, count_built, decode_find,
    insert_live_at, open_local_fixture, search_built, text, window_on, with_window,
};
use super::{Count, Method, ParseError, V1Params};

const HEX_UPPER: &str = "AABBCCDDEEFF001122334455";
const HEX_LOWER: &str = "aabbccddeeff001122334455";
const UUID: &str = "550e8400-e29b-41d4-a716-446655440000";
const ISO: &str = "2026-01-15T00:00:00.000Z";

fn built(raw: &str) -> (Filter<Col>, Visibility) {
    build(&decode_find(raw), &ENTRIES, Method::Read, NOW).expect("build")
}
fn err(raw: &str) -> ParseError {
    build(&decode_find(raw), &ENTRIES, Method::Read, NOW).expect_err("err")
}
fn instant(ms: i64) -> Value {
    Value::Instant(EpochMillis::new(ms))
}
fn no_date_cmp(filter: &Filter<Col>) -> bool {
    match filter {
        Filter::Cmp { col: Col::Date, .. } => false,
        Filter::And(parts) | Filter::Or(parts) => parts.iter().all(no_date_cmp),
        Filter::Not(inner) => no_date_cmp(inner),
        _ => true,
    }
}

#[test]
fn c20_empty_find_adds_window() {
    let (read, vis) = built("");
    assert_eq!(read, window_on(Col::Date));
    match &read {
        Filter::Cmp {
            value: Value::Instant(t),
            op: CmpOp::Gte,
            ..
        } => assert_eq!(t.get(), WINDOW_MS),
        other => panic!("{other:?}"),
    }
    assert_eq!(vis, Visibility::Live);
    let (delete, vis) = build(&decode_find(""), &ENTRIES, Method::Delete, NOW).expect("delete");
    assert_eq!(delete, window_on(Col::Date));
    assert_eq!(vis, Visibility::All);
}

#[test]
fn c25_datestring_suppresses_window() {
    assert_eq!(
        built(&format!("find[dateString][$gte]={ISO}")).0,
        cmp(Col::DateString, CmpOp::Gte, instant(1_768_435_200_000))
    );
}

#[test]
fn c27_c28_hex_and_uuid_id() {
    let (hex, _) = built(&format!("find[_id]={HEX_UPPER}"));
    assert_eq!(hex, cmp(Col::NsId, CmpOp::Eq, text(HEX_LOWER)));
    assert!(no_date_cmp(&hex));
    let (uuid, _) = built(&format!("find[_id]={UUID}"));
    assert_eq!(
        uuid,
        Filter::Or(vec![
            cmp(Col::Identifier, CmpOp::Eq, text(UUID)),
            cmp(Col::NsId, CmpOp::Eq, text(UUID)),
        ])
    );
    assert!(no_date_cmp(&uuid));
}

#[test]
fn c34_or_datestring_still_windows() {
    let (filter, _) = built(&format!(
        "find[$or][0][type]=sgv&find[$or][1][dateString]={ISO}"
    ));
    assert_eq!(
        filter,
        with_window(
            Filter::Or(vec![
                cmp(Col::Kind, CmpOp::Eq, text("sgv")),
                cmp(Col::DateString, CmpOp::Eq, instant(1_768_435_200_000)),
            ]),
            Col::Date
        )
    );
}

#[test]
fn c36_falsy_top_level_dates() {
    let window = window_on(Col::Date);
    assert_eq!(built("find[date]=").0, window);
    assert_eq!(built("find[date]=abc").0, window);
    assert_eq!(built("find[date]=0").0, window);
    assert_eq!(
        build(
            &decode_find("find[created_at]="),
            &TREATMENTS,
            Method::Read,
            NOW
        )
        .expect("created_at empty")
        .0,
        window_on(Col::CreatedAt)
    );
    assert_eq!(
        built("find[dateString]=").0,
        with_window(Filter::Or(vec![]), Col::Date)
    );
    assert_eq!(err("find[dateString]=abc"), ParseError::BadDate);
    assert_eq!(
        build(
            &decode_find("find[created_at]=abc"),
            &TREATMENTS,
            Method::Read,
            NOW
        )
        .expect_err("created_at abc"),
        ParseError::BadDate
    );
}

#[test]
fn c38_count_independent_of_window() {
    let params = V1Params::decode("count=5").expect("decode");
    assert_eq!(
        resolve(&params, Method::Read).expect("count").count,
        Count::Limit(5)
    );
    assert_eq!(
        build(params.find().expect("find"), &ENTRIES, Method::Read, NOW)
            .expect("build")
            .0,
        window_on(Col::Date)
    );
    assert_eq!(
        resolve(
            &V1Params::decode("count=100000").expect("decode"),
            Method::Read
        )
        .expect("count")
        .count,
        Count::Limit(100_000)
    );
    let bad = V1Params::decode("count[101]=1&find[date][$gte]=1768464000000").expect("decode");
    assert_eq!(resolve(&bad, Method::Read), Err(ParseError::BadCountRead));
    let bad_date = V1Params::decode("count[101]=1&find[date][$gte]=abc").expect("decode");
    assert_eq!(
        resolve(&bad_date, Method::Read),
        Err(ParseError::BadCountRead)
    );
    let window = built("").0;
    assert_eq!(window, window_on(Col::Date));
    window.validate().expect("validate");
}

#[test]
fn f2b_or_date_still_windows() {
    assert_eq!(
        built("find[$or][0][date][$gte]=1768464000000").0,
        with_window(
            Filter::Or(vec![cmp(Col::Date, CmpOp::Gte, instant(1_768_464_000_000))]),
            Col::Date
        )
    );
}

#[test]
fn f6_id_in_ne_uuid_or_and_empty() {
    assert_eq!(
        built(&format!(
            "find[_id][$in][]={HEX_UPPER}&find[_id][$in][]={UUID}"
        ))
        .0,
        Filter::In {
            col: Col::NsId,
            values: vec![text(HEX_LOWER), text(UUID)],
            negated: false,
        }
    );
    assert_eq!(
        built(&format!("find[_id][$ne]={HEX_UPPER}")).0,
        cmp(Col::NsId, CmpOp::Ne, text(HEX_LOWER))
    );
    assert_eq!(
        built(&format!("find[_id]={UUID}&find[$or][0][type]=sgv")).0,
        Filter::And(vec![
            Filter::Or(vec![cmp(Col::Kind, CmpOp::Eq, text("sgv"))]),
            Filter::Or(vec![
                cmp(Col::Identifier, CmpOp::Eq, text(UUID)),
                cmp(Col::NsId, CmpOp::Eq, text(UUID)),
            ]),
        ])
    );
    assert_eq!(
        built("find[_id]=").0,
        with_window(Filter::Or(vec![]), Col::Date)
    );
}

#[test]
fn f7_date_zero_is_window_only() {
    assert_eq!(built("find[date]=0").0, window_on(Col::Date));
}

#[test]
fn f11_set_top_type_and_id() {
    let mut params = V1Params::decode("").expect("decode");
    params
        .find_mut()
        .expect("find")
        .set_top("type", RawNode::Leaf("sgv".to_owned()));
    let (filter, _) =
        build(params.find().expect("find"), &ENTRIES, Method::Read, NOW).expect("type");
    assert_eq!(
        filter,
        with_window(cmp(Col::Kind, CmpOp::Eq, text("sgv")), Col::Date)
    );

    let mut params = V1Params::decode("").expect("decode");
    params
        .find_mut()
        .expect("find")
        .set_top("_id", RawNode::Leaf(HEX_LOWER.to_owned()));
    let (filter, _) = build(params.find().expect("find"), &ENTRIES, Method::Read, NOW).expect("id");
    assert_eq!(filter, cmp(Col::NsId, CmpOp::Eq, text(HEX_LOWER)));
    assert!(no_date_cmp(&filter));

    params.find_mut().expect("find").remove_top("_id");
    let (filter, _) =
        build(params.find().expect("find"), &ENTRIES, Method::Read, NOW).expect("removed");
    assert_eq!(filter, window_on(Col::Date));
}

#[test]
fn k1_empty_typed_non_date_is_bad_value() {
    assert_eq!(err("find[sgv]="), ParseError::BadValue);
    assert_eq!(err("find[is_cal]="), ParseError::BadValue);
}

#[test]
fn k3_slash_regex_eq_ne_and_flags() {
    match build(
        &decode_find("find[eventType][$eq]=/Note/i"),
        &TREATMENTS,
        Method::Read,
        NOW,
    )
    .expect("eq")
    .0
    {
        Filter::And(parts) => match &parts[..] {
            [Filter::Regex { pattern, .. }, _] => assert_eq!(pattern.as_str(), "(?i)Note"),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
    match build(
        &decode_find("find[eventType][$ne]=/x/"),
        &TREATMENTS,
        Method::Read,
        NOW,
    )
    .expect("ne")
    .0
    {
        Filter::And(parts) => match &parts[..] {
            [Filter::Not(inner), _] => match inner.as_ref() {
                Filter::Regex { pattern, .. } => assert_eq!(pattern.as_str(), "x"),
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
    assert_eq!(
        build(
            &decode_find("find[eventType]=/x/g"),
            &TREATMENTS,
            Method::Read,
            NOW
        )
        .expect_err("g"),
        ParseError::BadRegex
    );
}

#[test]
fn k4_javascript_inside_eq() {
    assert_eq!(err("find[type][$eq][$where]=1"), ParseError::JavaScript);
}

#[test]
fn k5_plain_key_predicate_unknown() {
    assert_eq!(err("find[a][b]=1"), ParseError::UnknownField);
}

#[test]
fn kd_unclosed_leftover_and_prototype_names() {
    let unclosed = V1Params::decode("find[a][b=1").expect("unclosed");
    assert!(unclosed.find().expect("find").is_empty());
    let leftover = V1Params::decode("find[a]x=1").expect("leftover");
    assert!(leftover.find().expect("find").is_empty());
    let proto = decode_find("find[constructor]=1&find[toString]=1");
    assert_eq!(
        proto.get("constructor").and_then(RawNode::as_leaf),
        Some("1")
    );
    assert_eq!(proto.get("toString").and_then(RawNode::as_leaf), Some("1"));
    assert_eq!(err("find[constructor]=1"), ParseError::UnknownField);
}

#[test]
fn not_stays_unsupported() {
    assert_eq!(
        err("find[sgv][$not][$exists]=true"),
        ParseError::unsupported("$not", OperatorWhere::FieldFilter)
    );
}

#[tokio::test]
async fn c33_f10_k2_fixture() {
    let db = open_local_fixture().await;
    let raw = "find[sgv][$gte]=100&find[date][$gte]=1768464000000";
    assert_eq!(count_built(&db, raw, &ENTRIES, Method::Read).await, 3);
    let mut ids = search_built(&db, raw, &ENTRIES, Method::Read).await;
    ids.sort_unstable();
    assert_eq!(ids, vec![1, 2, 5]);

    assert_eq!(
        count_built(&db, "find[device]=a'", &ENTRIES, Method::Read).await,
        0
    );
    assert_eq!(
        search_built(&db, "find[device]=a", &ENTRIES, Method::Read).await,
        vec![3]
    );

    assert_eq!(
        count_built(&db, "find[isValid]=true", &ENTRIES, Method::Read).await,
        6
    );
    assert_eq!(
        count_built(&db, "find[isValid][$exists]=true", &ENTRIES, Method::Read).await,
        7
    );
    db.close().await;
}

#[tokio::test]
async fn empty_id_and_datestring_match_nothing() {
    let db = open_local_fixture().await;
    assert_eq!(
        count_built(&db, "find[_id]=", &ENTRIES, Method::Read).await,
        0
    );
    assert_eq!(
        count_built(&db, "find[_id]=", &ENTRIES, Method::Delete).await,
        0
    );
    assert_eq!(
        count_built(&db, "find[dateString]=", &ENTRIES, Method::Read).await,
        0
    );
    assert_eq!(
        count_built(&db, "find[dateString]=", &ENTRIES, Method::Delete).await,
        0
    );
    db.close().await;
}

#[tokio::test]
async fn c39_window_excludes_old_row() {
    let db = open_local_fixture().await;
    insert_live_at(&db, 8, NOW_MS - 432_000_000).await;
    assert_eq!(count_built(&db, "", &ENTRIES, Method::Read).await, 6);
    assert_eq!(
        count_built(&db, "find[date][$gte]=0", &ENTRIES, Method::Read).await,
        7
    );
    db.close().await;
}

#[test]
fn regex_on_instant_still_operator() {
    assert_eq!(
        err("find[date][$regex]=1"),
        ParseError::Invalid(InvalidQuery::Operator)
    );
}
