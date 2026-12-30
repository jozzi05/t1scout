//! Nightscout rows for the shared core treatments query fixture.

use sqlx::SqlitePool;
use t1scout_core::id::CoreId;
use t1scout_core::time::EpochMillis;
use t1scout_core::treatments::query_fixture::{self, FOUR_DAY_MS, SERIES_END, SERIES_ROWS};

use super::doc::NsTreatmentRow;

/// Lowercase 24-hex `_id` of the `id_kind` 0 fixture row (xDrip4iOS X11).
pub(crate) const HEX24_NS_ID: &str = "65a4f00000000000000000b1";
/// Synthetic UUID stored as `identifier` for the UUID `_id` rewrite plan.
pub(crate) const UUID_IDENT: &str = "a1b2c3d4-0000-4000-8000-0000000000aa";
/// `occurred_at` of the live core row that has no `ns_treatments` companion.
pub(crate) const JOIN_MISS_AT: i64 = SERIES_END - 2_012;
/// `occurred_at` of the companion whose `extra` holds synthetic JSON.
pub(crate) const EXTRA_JSON_AT: i64 = SERIES_END - 2_010;
/// Nightscout `_id` of the extra-JSON companion (`lower(hex(id))` of core id 10010).
pub(crate) const EXTRA_JSON_NS_ID: &str = "0000000000000000000000000000271a";

const EXTRA_CORE_FIRST: i64 = 10_001;

/// Seeds the core fixture, one `ns_treatments` row per core row, then the surveyed extra rows.
pub(crate) async fn seed_ns(pool: &SqlitePool) {
    query_fixture::seed(pool).await;
    sqlx::query(
        "INSERT INTO ns_treatments (
             treatment_id, ns_id, id_kind, app, client_id, client_uuid, identifier, units_text,
             profile_plugin
         )
         SELECT id,
                lower(hex(id)),
                1,
                'synthetic-app',
                CASE WHEN (rowid % 50) = 0 THEN printf('trio-%d', rowid) ELSE NULL END,
                CASE WHEN (rowid % 200) = 0 THEN printf('xdrip-%d', rowid) ELSE NULL END,
                CASE WHEN (rowid % 150) = 0 THEN printf('ident-%d', rowid) ELSE NULL END,
                CASE WHEN glucose_unit = 'mmol/L' THEN 'mmol' ELSE NULL END,
                CASE WHEN (rowid % 250) = 0 THEN 'synthetic.LocalProfilePlugin' ELSE NULL END
         FROM treatments",
    )
    .execute(pool)
    .await
    .expect("seed ns_treatments");

    sqlx::query(
        "INSERT INTO treatments (id, modified_at, server_created_at, deleted_at, occurred_at, event_type, duration_min, author)
         VALUES
           (unhex(printf('%032x', ?1 + 0)), ?2 - 2001, ?2 - 2001, NULL, ?2 - 2001, 'Carb Correction', NULL, NULL),
           (unhex(printf('%032x', ?1 + 1)), ?2 - 2002, ?2 - 2002, NULL, ?2 - 2002, 'Correction Bolus', NULL, NULL),
           (unhex(printf('%032x', ?1 + 2)), ?2 - 2003, ?2 - 2003, NULL, ?2 - 2003, 'Bolus Wizard', NULL, NULL),
           (unhex(printf('%032x', ?1 + 3)), ?2 - 2004, ?2 - 2004, NULL, ?2 - 2004, 'Profile Switch', NULL, NULL),
           (unhex(printf('%032x', ?1 + 4)), ?2 - 2005, ?2 - 2005, NULL, ?2 - 2005, 'Profile Switch', NULL, NULL),
           (unhex(printf('%032x', ?1 + 5)), ?2 - 2006, ?2 - 2006, NULL, ?2 - 2006, 'Temporary Target', 30.0, NULL),
           (unhex(printf('%032x', ?1 + 6)), ?2 - 2007, ?2 - 2007, NULL, ?2 - 2007, 'Note', NULL, 'Trio'),
           (unhex(printf('%032x', ?1 + 7)), ?2 - 2008, ?2 - 2008, NULL, ?2 - 2008, 'Note', NULL, 'synthetic-other'),
           (unhex(printf('%032x', ?1 + 8)), ?3, ?3, NULL, ?3, 'Note', NULL, NULL),
           (unhex(printf('%032x', ?1 + 9)), ?4, ?4, NULL, ?4, 'Note', NULL, NULL),
           (unhex(printf('%032x', ?1 + 10)), ?2 - 2011, ?2 - 2011, NULL, ?2 - 2011, 'Note', NULL, NULL),
           (unhex(printf('%032x', ?1 + 11)), ?2 - 2009, ?2 - 2009, NULL, ?2 - 2009, 'Note', NULL, NULL)",
    )
    .bind(EXTRA_CORE_FIRST)
    .bind(SERIES_END)
    .bind(JOIN_MISS_AT)
    .bind(EXTRA_JSON_AT)
    .execute(pool)
    .await
    .expect("seed extra treatments");

    sqlx::query(
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, app, profile_plugin, extra, identifier)
         VALUES
           (unhex(printf('%032x', ?1 + 0)), printf('%032x', ?1 + 0), 1, 'synthetic-app', NULL, NULL, NULL),
           (unhex(printf('%032x', ?1 + 1)), printf('%032x', ?1 + 1), 1, 'synthetic-app', NULL, NULL, NULL),
           (unhex(printf('%032x', ?1 + 2)), printf('%032x', ?1 + 2), 1, 'synthetic-app', NULL, NULL, NULL),
           (unhex(printf('%032x', ?1 + 3)), printf('%032x', ?1 + 3), 1, 'synthetic-app', 'synthetic.LocalProfilePlugin', NULL, NULL),
           (unhex(printf('%032x', ?1 + 4)), printf('%032x', ?1 + 4), 1, 'synthetic-app', 'synthetic.OtherPlugin', NULL, NULL),
           (unhex(printf('%032x', ?1 + 5)), printf('%032x', ?1 + 5), 1, 'synthetic-app', NULL, NULL, NULL),
           (unhex(printf('%032x', ?1 + 6)), printf('%032x', ?1 + 6), 1, 'synthetic-app', NULL, NULL, NULL),
           (unhex(printf('%032x', ?1 + 7)), printf('%032x', ?1 + 7), 1, 'synthetic-app', NULL, NULL, NULL),
           (unhex(printf('%032x', ?1 + 9)), ?2, 1, 'synthetic-app', NULL, jsonb('{\"insulinType\":\"synthetic\"}'), NULL),
           (unhex(printf('%032x', ?1 + 10)), ?3, 0, 'synthetic-app', NULL, NULL, NULL),
           (unhex(printf('%032x', ?1 + 11)), printf('%032x', ?1 + 11), 1, 'synthetic-app', NULL, NULL, ?4)",
    )
    .bind(EXTRA_CORE_FIRST)
    .bind(EXTRA_JSON_NS_ID)
    .bind(HEX24_NS_ID)
    .bind(UUID_IDENT)
    .execute(pool)
    .await
    .expect("seed extra ns_treatments");

    let missing: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM treatments t
         LEFT JOIN ns_treatments n ON n.treatment_id = t.id
         WHERE n.treatment_id IS NULL",
    )
    .fetch_one(pool)
    .await
    .expect("join-miss count");
    assert_eq!(
        missing, 1,
        "every core row except the join-miss has a companion"
    );

    let uuids: i64 =
        sqlx::query_scalar("SELECT count(*) FROM ns_treatments WHERE client_uuid IS NOT NULL")
            .fetch_one(pool)
            .await
            .expect("client_uuid count");
    assert!(uuids >= 1, "fixture needs at least one client_uuid");

    let window_uuids: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM ns_treatments n
         JOIN treatments t ON t.id = n.treatment_id
         WHERE n.client_uuid IS NOT NULL AND t.occurred_at >= ?",
    )
    .bind(SERIES_END - FOUR_DAY_MS)
    .fetch_one(pool)
    .await
    .expect("window client_uuid count");
    assert!(
        window_uuids >= 1,
        "fixture needs at least one client_uuid inside the 4-day window"
    );

    for event_type in [
        "Carb Correction",
        "Meal Bolus",
        "Correction Bolus",
        "Bolus Wizard",
    ] {
        let n: i64 = sqlx::query_scalar("SELECT count(*) FROM treatments WHERE event_type = ?")
            .bind(event_type)
            .fetch_one(pool)
            .await
            .expect("N12 event type");
        assert!(n >= 1, "fixture needs at least one {event_type}");
    }

    let live_ties: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM treatments WHERE occurred_at = ? AND deleted_at IS NULL",
    )
    .bind(SERIES_END)
    .fetch_one(pool)
    .await
    .expect("live tie count");
    assert!(
        live_ties >= 2,
        "fixture needs at least two live rows that share one occurred_at"
    );

    let hex24: i64 =
        sqlx::query_scalar("SELECT count(*) FROM ns_treatments WHERE ns_id = ? AND id_kind = 0")
            .bind(HEX24_NS_ID)
            .fetch_one(pool)
            .await
            .expect("24-hex row");
    assert_eq!(hex24, 1, "fixture needs the 24-hex id_kind 0 row");

    let distinct_uuids: i64 = sqlx::query_scalar(
        "SELECT count(DISTINCT client_uuid) FROM ns_treatments WHERE client_uuid IS NOT NULL",
    )
    .fetch_one(pool)
    .await
    .expect("distinct uuid");
    assert_eq!(distinct_uuids, uuids, "each seeded client_uuid is unique");

    let ids: i64 =
        sqlx::query_scalar("SELECT count(*) FROM ns_treatments WHERE client_id IS NOT NULL")
            .fetch_one(pool)
            .await
            .expect("client_id count");
    assert!(ids >= 1, "fixture needs at least one client_id");

    let window_ids: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM ns_treatments n
         JOIN treatments t ON t.id = n.treatment_id
         WHERE n.client_id IS NOT NULL AND t.occurred_at >= ?",
    )
    .bind(SERIES_END - FOUR_DAY_MS)
    .fetch_one(pool)
    .await
    .expect("window client_id count");
    assert!(
        window_ids >= 1,
        "fixture needs at least one client_id inside the 4-day window"
    );

    let older_ids: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM ns_treatments n
         JOIN treatments t ON t.id = n.treatment_id
         WHERE n.client_id IS NOT NULL AND t.occurred_at < ?",
    )
    .bind(SERIES_END - FOUR_DAY_MS)
    .fetch_one(pool)
    .await
    .expect("older client_id count");
    assert!(
        older_ids >= 1,
        "fixture needs at least one client_id older than 4 days"
    );

    let distinct_ids: i64 = sqlx::query_scalar(
        "SELECT count(DISTINCT client_id) FROM ns_treatments WHERE client_id IS NOT NULL",
    )
    .fetch_one(pool)
    .await
    .expect("distinct client_id");
    assert_eq!(distinct_ids, ids, "each seeded client_id is unique");

    let core_n: i64 = sqlx::query_scalar("SELECT count(*) FROM treatments")
        .fetch_one(pool)
        .await
        .expect("core count");
    assert_eq!(core_n, SERIES_ROWS + 8 + 12);
}

/// Core id of the every-column `ns_treatments` fixture.
pub(crate) const EVERY_NS_CORE: [u8; 16] = [0x31; 16];
/// Non-hex string `_id` (`id_kind` 1).
pub(crate) const EVERY_NS_ID: &str = "legacy-every-col-ns-id";
/// UUID identifier used by the uuid get path and `get_by_identifier`.
pub(crate) const EVERY_NS_IDENTIFIER: &str = "a1b2c3d4-0000-4000-8000-00000000c0de";
/// `occurred_at` of the every-column core row.
pub(crate) const EVERY_NS_AT: i64 = 1_768_464_000_123;
const EVERY_NS_DATE_AT: i64 = 1_768_464_000_456;

/// Expected companion of [`seed_every_ns_column`].
pub(crate) fn every_ns_column_row() -> NsTreatmentRow {
    NsTreatmentRow {
        ns_id: EVERY_NS_ID.to_owned(),
        id_kind: 1,
        identifier: Some(EVERY_NS_IDENTIFIER.to_owned()),
        subject: Some("synthetic-subject".to_owned()),
        modified_by: Some("synthetic-modified".to_owned()),
        app: Some("synthetic-app".to_owned()),
        is_read_only: Some(true),
        read_only: Some(false),
        readonly: None,
        sync_identifier: Some("synthetic-sync".to_owned()),
        client_id: Some("synthetic-client-id".to_owned()),
        client_uuid: Some("synthetic-client-uuid".to_owned()),
        nsclient_id: Some("synthetic-nsclient".to_owned()),
        client_ids_numeric: 5,
        pump_id: Some(42),
        pump_serial: Some("synthetic-pump-serial".to_owned()),
        pump_type: Some("synthetic-pump-type".to_owned()),
        profile_plugin: Some("synthetic.EveryColPlugin".to_owned()),
        is_announcement: Some(true),
        date_at: Some(EpochMillis::new(EVERY_NS_DATE_AT)),
        units_text: Some("mmol".to_owned()),
        pre_bolus_min: Some(7.5),
        extra: Some("{\"unknownField\":\"synthetic\"}".to_owned()),
    }
}

/// Seeds one core treatment and one `ns_treatments` row with every column set to a distinct value.
pub(crate) async fn seed_every_ns_column(pool: &SqlitePool) -> CoreId {
    let id = CoreId::from_bytes(EVERY_NS_CORE);
    sqlx::query("INSERT INTO treatments (id, occurred_at) VALUES (?1, ?2)")
        .bind(id.as_bytes().to_vec())
        .bind(EVERY_NS_AT)
        .execute(pool)
        .await
        .expect("core row");
    sqlx::query(
        "INSERT INTO ns_treatments (
             treatment_id, ns_id, id_kind, identifier, subject, modified_by, app,
             is_read_only, read_only, readonly, sync_identifier, client_id, client_uuid,
             nsclient_id, client_ids_numeric, pump_id, pump_serial, pump_type, profile_plugin,
             is_announcement, date_at, units_text, pre_bolus_min, extra
         ) VALUES (
             ?1, ?2, 1, ?3, ?4, ?5, ?6, 1, 0, NULL, ?7, ?8, ?9, ?10, 5, ?11, ?12, ?13, ?14,
             1, ?15, ?16, ?17, jsonb(?18)
         )",
    )
    .bind(id.as_bytes().to_vec())
    .bind(EVERY_NS_ID)
    .bind(EVERY_NS_IDENTIFIER)
    .bind("synthetic-subject")
    .bind("synthetic-modified")
    .bind("synthetic-app")
    .bind("synthetic-sync")
    .bind("synthetic-client-id")
    .bind("synthetic-client-uuid")
    .bind("synthetic-nsclient")
    .bind(42_i64)
    .bind("synthetic-pump-serial")
    .bind("synthetic-pump-type")
    .bind("synthetic.EveryColPlugin")
    .bind(EVERY_NS_DATE_AT)
    .bind("mmol")
    .bind(7.5_f64)
    .bind(r#"{"unknownField":"synthetic"}"#)
    .execute(pool)
    .await
    .expect("ns row");
    id
}
