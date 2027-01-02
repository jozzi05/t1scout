//! Nightscout device-status query mapping: allow-list, extension contract, field semantics against stored rows.

use std::sync::Arc;

use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::devicestatus::{DeviceStatusColumn, DeviceStatusTable};
use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::number::FiniteF64;
use t1scout_core::query::test_support::{
    assert_extension_contract, assert_field_map_names_unique, assert_select_columns_unique,
};
use t1scout_core::query::{
    CmpOp, Column, DEFAULT_STATEMENT_BUDGET, Field, FieldMap, Filter, InvalidQuery, PageQuery,
    QueryExtension, Table, Value, ValueType,
};
use t1scout_core::test_db::{self, TestDb};
use t1scout_core::time::{DocInstant, EpochMillis};

use super::query::{
    DEVICESTATUS, DEVICESTATUS_FIELDS, DevicestatusField, NsDevicestatusColumn, NsDevicestatusExt,
    V1_DEFAULT_SORT,
};
use super::{DevicestatusStore, prepare_v1_devicestatus_post_sync};
use crate::ids::NsIdSource;
use crate::v1_query::{Method, V1Params, build_find};

const T: i64 = 1_768_464_000_000;

/// Nightscout API names of `ns_devicestatus` columns. Exact, case-sensitive.
const NS_FIELDS: FieldMap<NsDevicestatusColumn> = FieldMap::new(&[
    ("_id", NsDevicestatusColumn::NsIdMatch),
    ("identifier", NsDevicestatusColumn::Identifier),
    ("uploaderBattery", NsDevicestatusColumn::UploaderBattery),
]);

fn now() -> EpochMillis {
    EpochMillis::new(T + 1_000)
}

fn store(db: &TestDb) -> DevicestatusStore {
    DevicestatusStore::new(
        db.pool.clone(),
        Clock::fixed(now()),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    )
}

/// Posts `body` and returns the core ids in request order.
async fn post(store: &DevicestatusStore, body: &str) -> Vec<CoreId> {
    let docs = prepare_v1_devicestatus_post_sync(
        body.as_bytes(),
        DocInstant::new(now().get()).expect("now"),
    )
    .expect("prepare");
    store
        .write_v1(t1scout_core::audit::test_audit_context(), docs)
        .await
        .expect("write")
        .into_iter()
        .map(|w| w.row)
        .collect()
}

/// The filter a v1 GET with `raw` runs (4-day window included).
fn read_filter(raw: &str) -> Filter<DevicestatusField> {
    let params = V1Params::decode(raw).expect("decode");
    let (filter, _) = build_find(
        params.find().expect("find"),
        &DEVICESTATUS,
        Method::Read,
        now(),
    )
    .expect("build");
    filter
}

async fn matching(store: &DevicestatusStore, raw: &str) -> Vec<CoreId> {
    let q = PageQuery {
        filter: read_filter(raw),
        visibility: DEVICESTATUS.default_visibility,
        sort: vec![V1_DEFAULT_SORT],
        limit: 100,
        residual_leading_sort: false,
    };
    let mut ids: Vec<CoreId> = store
        .search_page(&q, None, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("page")
        .rows
        .into_iter()
        .map(|hit| hit.core.id)
        .collect();
    ids.sort_unstable();
    ids
}

/// True when `filter` (possibly under the window `And`) has a `Cmp` on `col` with `value`.
fn has_cmp(filter: &Filter<DevicestatusField>, col: DevicestatusField, value: &Value) -> bool {
    match filter {
        Filter::Cmp {
            col: found,
            op: CmpOp::Eq,
            value: v,
        } => *found == col && v == value,
        Filter::And(children) => children.iter().any(|f| has_cmp(f, col, value)),
        _ => false,
    }
}

#[tokio::test]
async fn ns_extension_contract() {
    let db = test_db::open().await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    assert_extension_contract::<NsDevicestatusExt>(&mut conn, &NS_FIELDS).await;
    drop(conn);
    assert_select_columns_unique::<NsDevicestatusExt>("ext_");
    db.close().await;
}

#[test]
fn every_field_name_is_unique_and_in_columns() {
    assert_field_map_names_unique(&DEVICESTATUS_FIELDS);
    assert_field_map_names_unique(&NS_FIELDS);
    for name in DEVICESTATUS_FIELDS.names() {
        match DEVICESTATUS_FIELDS.get(name).expect("mapped") {
            Field::Core(col) => {
                assert!(DeviceStatusTable::columns().contains(&col), "{name}");
                assert!(NS_FIELDS.get(name).is_err(), "{name}");
            }
            Field::Ext(col) => {
                assert!(NsDevicestatusExt::columns().contains(&col), "{name}");
                assert_eq!(NS_FIELDS.get(name), Ok(col), "{name}");
            }
        }
    }
    assert_eq!(DEVICESTATUS_FIELDS.names().count(), 18);
}

#[test]
fn instant_fields_all_have_instant_src() {
    let instants: Vec<&str> = DEVICESTATUS_FIELDS
        .names()
        .filter(|name| {
            DEVICESTATUS_FIELDS.get(name).expect("mapped").def().ty == ValueType::Instant
        })
        .collect();
    assert_eq!(instants, vec!["created_at"]);
    let sources: Vec<&str> = DEVICESTATUS.instant_src.iter().map(|(n, _)| *n).collect();
    assert_eq!(sources, instants);
}

#[test]
fn unmapped_fields_are_unknown() {
    for name in [
        "pump.clock",
        "loop.enacted.timestamp",
        "isCharging",
        "uploader.isCharging",
        "openaps.suggested.predBGs",
        "predBGs",
        "utcOffset",
        "mills",
        "srvModified",
        "openaps.iob",
    ] {
        assert_eq!(
            DEVICESTATUS_FIELDS.get(name),
            Err(InvalidQuery::UnknownField),
            "{name}"
        );
    }
}

#[tokio::test]
async fn uploader_battery_top_level_maps_to_ns_column() {
    assert_eq!(
        DEVICESTATUS_FIELDS.get("uploaderBattery"),
        Ok(Field::Ext(NsDevicestatusColumn::UploaderBattery))
    );
    let filter = read_filter("find[uploaderBattery]=50");
    assert!(has_cmp(
        &filter,
        Field::Ext(NsDevicestatusColumn::UploaderBattery),
        &Value::Real(FiniteF64::try_from(50.0).expect("finite"))
    ));
    let db = test_db::open().await;
    let store = store(&db);
    let ids = post(
        &store,
        &format!(r#"[{{"created_at":{T},"uploaderBattery":50}},{{"created_at":{T},"uploader":{{"battery":50}}}}]"#),
    )
    .await;
    assert_eq!(
        matching(&store, "find[uploaderBattery]=50").await,
        vec![ids[0]]
    );
    db.close().await;
}

#[tokio::test]
async fn uploader_dot_battery_maps_to_core_child() {
    assert_eq!(
        DEVICESTATUS_FIELDS.get("uploader.battery"),
        Ok(Field::Core(DeviceStatusColumn::UploaderBattery))
    );
    let db = test_db::open().await;
    let store = store(&db);
    let ids = post(
        &store,
        &format!(r#"[{{"created_at":{T},"uploaderBattery":50}},{{"created_at":{T},"uploader":{{"battery":50}}}}]"#),
    )
    .await;
    assert_eq!(
        matching(&store, "find[uploader.battery]=50").await,
        vec![ids[1]]
    );
    assert_eq!(
        matching(&store, "find[uploader.battery][$lt]=60").await,
        vec![ids[1]]
    );
    db.close().await;
}

/// KD-93: Nightscout matches any element of an `openaps.iob` array; t1scout compares the typed column, which holds
/// `openaps.iob[0].iob` only.
#[tokio::test]
async fn openaps_iob_array_filters_first_element_only() {
    let db = test_db::open().await;
    let store = store(&db);
    let ids = post(
        &store,
        &format!(
            r#"[{{"created_at":{T},"openaps":{{"iob":[{{"iob":1.5}},{{"iob":2.5}}]}}}},
                {{"created_at":{T},"openaps":{{"iob":[{{"iob":2.5}},{{"iob":1.5}}]}}}}]"#
        ),
    )
    .await;
    assert_eq!(
        matching(&store, "find[openaps.iob.iob]=1.5").await,
        vec![ids[0]]
    );
    assert_eq!(
        matching(&store, "find[openaps.iob.iob]=2.5").await,
        vec![ids[1]]
    );
    db.close().await;
}
