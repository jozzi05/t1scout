//! Failed authentication through the router: what is counted, under which address and kind, that the
//! request path never writes, and what reaches the audit log.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use axum::extract::ConnectInfo;
use axum::http::HeaderMap;
use axum::middleware::map_response_with_state;
use sqlx::{Connection, Row, SqliteConnection};
use t1scout_core::audit::{AuthFailureGroup, AuthFailureKind};
use t1scout_core::clock::Clock;
use t1scout_core::db::sqlite_connect_options;

use super::*;
use crate::auth::{FailedAuthRecorder, count_denied, spawn_failure_flush};
use crate::{ClientIpSource, try_router, with_outer_layers};

const PEER: IpAddr = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 9));
const ENTRIES: &str = "/api/v1/entries";
/// A well-formed SHA-1 that is not the secret's.
const WRONG_SHA1: &str = "486a486a486a486a486a486a486a486a486a486a";

/// The test routes behind the production layers a failed request passes: the client-IP layers and the
/// denial hook.
fn app(h: &Harness) -> Router {
    with_outer_layers(
        test_router(h.state.clone()).layer(map_response_with_state(h.state.clone(), count_denied)),
        ClientIpSource::ConnectInfo,
    )
}

fn request(uri: &str, headers: &[(&str, &str)]) -> Request<Body> {
    request_from(PEER, uri, headers)
}

fn request_from(peer: IpAddr, uri: &str, headers: &[(&str, &str)]) -> Request<Body> {
    let mut builder = Request::builder().uri(uri);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let mut request = builder.body(Body::empty()).expect("request");
    request
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::new(peer, 50_000)));
    request
}

async fn send(app: Router, uri: &str, headers: &[(&str, &str)]) -> (StatusCode, HeaderMap, String) {
    let response = app.oneshot(request(uri, headers)).await.expect("oneshot");
    let status = response.status();
    let response_headers = response.headers().clone();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    (
        status,
        response_headers,
        String::from_utf8(bytes.to_vec()).expect("utf8"),
    )
}

async fn get(h: &Harness, uri: &str, headers: &[(&str, &str)]) -> StatusCode {
    send(app(h), uri, headers).await.0
}

/// The open window as `(address, kind, count)`, in a stable order.
fn counted(h: &Harness) -> Vec<(Option<IpAddr>, AuthFailureKind, u32)> {
    let mut groups: Vec<AuthFailureGroup> = h.state.auth_failures.drain();
    groups.sort_by_key(|g| (g.client_ip, g.kind.as_str()));
    groups
        .into_iter()
        .map(|g| (g.client_ip, g.kind, g.count))
        .collect()
}

async fn closed() -> Harness {
    Harness::new(PublicRead::Off, FlagsOn::default_secret()).await
}

/// Writes the open window the way shutdown does.
async fn flush(h: &Harness) {
    spawn_failure_flush(&h.state)
        .finish(Duration::from_secs(30))
        .await;
}

/// Every column of the `auth_failed` rows, rendered by SQLite's `quote()`, in a stable order.
async fn auth_failed_rows(h: &Harness) -> Vec<Vec<String>> {
    sqlx::query(
        "SELECT quote(at), quote(actor_kind), quote(actor_id), quote(client_ip), quote(action), quote(subject),
                quote(document_ids), quote(count), quote(target), quote(first_at), quote(last_at)
         FROM audit_log WHERE action = 'auth_failed' ORDER BY id",
    )
    .fetch_all(h.store.pool())
    .await
    .expect("rows")
    .iter()
    .map(|row| (0..11).map(|i| row.get::<String, _>(i)).collect())
    .collect()
}

async fn audit_row_count(h: &Harness) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM audit_log")
        .fetch_one(h.store.pool())
        .await
        .expect("count")
}

#[tokio::test]
async fn v1_bad_api_secret_is_counted_for_the_client_ip() {
    let h = closed().await;
    let status = get(&h, ENTRIES, &[("api-secret", WRONG_SHA1)]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(counted(&h), [(Some(PEER), AuthFailureKind::ApiSecret, 1)]);
}

#[tokio::test]
async fn v1_disabled_secret_source_is_counted_as_api_secret() {
    let h = closed().await;
    // The right secret, through the query source that is turned off.
    let status = get(&h, &format!("{ENTRIES}?secret={S32_SHA1}"), &[]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(counted(&h), [(Some(PEER), AuthFailureKind::ApiSecret, 1)]);
}

#[tokio::test]
async fn v1_bad_bearer_and_bad_query_token_are_counted_as_token() {
    let h = closed().await;
    let status = get(&h, ENTRIES, &[("authorization", "Bearer stub-wrong")]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let status = get(&h, &format!("{ENTRIES}?token=stub-wrong"), &[]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(counted(&h), [(Some(PEER), AuthFailureKind::Token, 2)]);
}

#[tokio::test]
async fn v1_bad_secret_and_bad_token_together_count_once_as_api_secret() {
    let h = closed().await;
    let status = get(
        &h,
        &format!("{ENTRIES}?token=stub-wrong"),
        &[("api-secret", WRONG_SHA1)],
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(counted(&h), [(Some(PEER), AuthFailureKind::ApiSecret, 1)]);
}

#[tokio::test]
async fn v3_bad_authorization_is_counted_as_token() {
    let h = closed().await;
    let unknown = [("authorization", "Bearer stub-wrong")];
    // v3 takes a JWT only: a raw access token does not resolve there.
    let raw_token = [("authorization", "Bearer stub-tok-read")];
    // Two `Authorization` headers are unusable (`V3Header::Bad`).
    let twice = [
        ("authorization", "Bearer stub-jwt-read"),
        ("authorization", "Bearer stub-jwt-read"),
    ];
    for headers in [&unknown[..], &raw_token[..], &twice[..]] {
        let (status, _, body) = send(app(&h), "/api/v3/entries", headers).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body, V3_BAD);
    }
    assert_eq!(counted(&h), [(Some(PEER), AuthFailureKind::Token, 3)]);
}

/// Also #547 AC 2: a valid token without a secret counts nothing, including the "no secret" values clients
/// send (`null`, empty).
#[tokio::test]
async fn no_credential_and_valid_credentials_are_not_counted() {
    let h = Harness::new(PublicRead::Read, FlagsOn::default_secret()).await;
    assert_ok(get(&h, ENTRIES, &[]).await);
    assert_ok(get(&h, "/api/v1/verifyauth-probe", &[]).await);
    assert_ok(get(&h, ENTRIES, &[("api-secret", S32_SHA1)]).await);
    let token = format!("{ENTRIES}?token=stub-tok-read");
    assert_ok(get(&h, &token, &[]).await);
    assert_ok(get(&h, &token, &[("api-secret", "null")]).await);
    assert_ok(get(&h, &token, &[("api-secret", "")]).await);
    assert_ok(get(&h, ENTRIES, &[("authorization", "Bearer stub-jwt-read")]).await);
    assert_ok(
        get(
            &h,
            "/api/v3/entries",
            &[("authorization", "Bearer stub-jwt-read")],
        )
        .await,
    );
    // v3 without a bearer credential is a 401, but nothing was presented: no header, or one that is not
    // `Bearer <value>` (both answer "Missing or bad access token or JWT").
    for headers in [
        &[][..],
        &[("authorization", "Bearer ")],
        &[("authorization", "Basic x")],
    ] {
        let (status, _, body) = send(app(&h), "/api/v3/entries", headers).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body, V3_MISSING);
    }
    assert_eq!(counted(&h), []);
}

/// #547 AC 1: the request is served through the token exactly as without the secret, and the wrong secret
/// counts once, on the flush only.
#[tokio::test]
async fn wrong_secret_with_a_valid_token_is_counted_and_served_as_today() {
    let mut h = closed().await;
    h.state.auth_failures = FailedAuthRecorder::new(Clock::fixed(EpochMillis::new(T)));
    let uri = format!("{ENTRIES}?token=stub-tok-read");
    let fixed_id = ("x-request-id", "547");
    let rows_before = audit_row_count(&h).await;

    let without_secret = send(app(&h), &uri, &[fixed_id]).await;
    let with_secret = send(app(&h), &uri, &[fixed_id, ("api-secret", WRONG_SHA1)]).await;
    assert_ok(with_secret.0);
    assert_eq!(with_secret, without_secret);
    // Nothing is written on the request path.
    assert_eq!(audit_row_count(&h).await, rows_before);

    flush(&h).await;
    assert_eq!(
        auth_failed_rows(&h).await,
        [[
            T.to_string(),
            "'anonymous'".to_owned(),
            "NULL".to_owned(),
            "'203.0.113.9'".to_owned(),
            "'auth_failed'".to_owned(),
            "NULL".to_owned(),
            "NULL".to_owned(),
            "1".to_owned(),
            "'api_secret'".to_owned(),
            T.to_string(),
            T.to_string(),
        ]]
    );
}

#[tokio::test]
async fn wrong_secret_with_a_valid_bearer_is_counted() {
    let h = closed().await;
    let headers = [
        ("authorization", "Bearer stub-jwt-read"),
        ("api-secret", WRONG_SHA1),
    ];
    assert_ok(get(&h, ENTRIES, &headers).await);
    assert_eq!(counted(&h), [(Some(PEER), AuthFailureKind::ApiSecret, 1)]);
}

#[tokio::test]
async fn disabled_secret_source_with_a_valid_token_is_counted() {
    let h = closed().await;
    // The right secret, through the query source that is turned off, next to a valid token.
    let uri = format!("{ENTRIES}?secret={S32_SHA1}&token=stub-tok-read");
    assert_ok(get(&h, &uri, &[]).await);
    assert_eq!(counted(&h), [(Some(PEER), AuthFailureKind::ApiSecret, 1)]);
}

#[tokio::test]
async fn secret_slot_that_authenticates_counts_nothing() {
    let h = closed().await;
    let token = format!("{ENTRIES}?token=stub-tok-read");
    assert_ok(get(&h, &token, &[("api-secret", S32_SHA1)]).await);
    // An access token in the secret slot (auth-secret-010) resolves the request itself.
    assert_ok(get(&h, &token, &[("api-secret", "stub-tok-read")]).await);
    assert_eq!(counted(&h), []);
}

/// Nightscout never tries the secret slot as an access token once a bearer JWT resolved
/// (auth-secret-010), so a token there is a secret that did not match.
#[tokio::test]
async fn access_token_in_secret_slot_next_to_a_valid_bearer_is_counted() {
    let h = closed().await;
    let headers = [
        ("authorization", "Bearer stub-jwt-read"),
        ("api-secret", "stub-tok-read"),
    ];
    assert_ok(get(&h, ENTRIES, &headers).await);
    assert_eq!(counted(&h), [(Some(PEER), AuthFailureKind::ApiSecret, 1)]);
}

/// The failed secret is counted; the refusal of the token is then not counted again as a denial.
#[tokio::test]
async fn wrong_secret_with_a_token_lacking_the_permission_counts_once() {
    let h = closed().await;
    let uri = format!("{ENTRIES}?token=stub-tok-none");
    let fixed_id = ("x-request-id", "547");
    let denied = send(app(&h), &uri, &[fixed_id]).await;
    assert_eq!(counted(&h), [(Some(PEER), AuthFailureKind::Denied, 1)]);

    let with_secret = send(app(&h), &uri, &[fixed_id, ("api-secret", WRONG_SHA1)]).await;
    assert_v1_401(with_secret.0, &with_secret.2);
    assert_eq!(with_secret, denied);
    assert_eq!(counted(&h), [(Some(PEER), AuthFailureKind::ApiSecret, 1)]);
}

#[tokio::test]
async fn wrong_secret_with_a_token_on_storage_failure_is_not_counted() {
    let h = closed().await;
    h.store.close().await;
    let uri = format!("{ENTRIES}?token=stub-tok-read");
    let status = get(&h, &uri, &[("api-secret", WRONG_SHA1)]).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(counted(&h), []);
}

#[tokio::test]
async fn v1_denial_without_credential_is_counted_as_denied() {
    let h = closed().await;
    let fixed_id = [("x-request-id", "486")];
    let denied = send(app(&h), ENTRIES, &fixed_id).await;
    assert_eq!(counted(&h), [(Some(PEER), AuthFailureKind::Denied, 1)]);

    // The client sees the same 401 as for a bad credential (auth-v1-005).
    assert_v1_401(denied.0, &denied.2);
    let bad_credential = send(
        app(&h),
        ENTRIES,
        &[("x-request-id", "486"), ("api-secret", WRONG_SHA1)],
    )
    .await;
    assert_eq!(denied, bad_credential);
}

#[tokio::test]
async fn v1_denial_of_a_valid_token_is_counted_as_denied() {
    let h = closed().await;
    let status = get(&h, &format!("{ENTRIES}?token=stub-tok-none"), &[]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // `require_authenticated` refuses a caller without a credential the same way.
    let status = get(&h, "/api/v1/authenticated-probe", &[]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(counted(&h), [(Some(PEER), AuthFailureKind::Denied, 2)]);
}

#[tokio::test]
async fn bad_credential_on_a_denied_route_is_counted_once() {
    let h = closed().await;
    let status = get(&h, ENTRIES, &[("api-secret", WRONG_SHA1)]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let status = get(
        &h,
        "/api/v1/authenticated-probe",
        &[("api-secret", WRONG_SHA1)],
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(counted(&h), [(Some(PEER), AuthFailureKind::ApiSecret, 2)]);
}

#[tokio::test]
async fn v3_forbidden_is_not_counted() {
    let h = closed().await;
    let status = get(
        &h,
        "/api/v3/entries",
        &[("authorization", "Bearer stub-jwt-none")],
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(counted(&h), []);
}

#[tokio::test]
async fn storage_failure_is_not_counted() {
    let h = closed().await;
    h.store.close().await;
    let status = get(&h, &format!("{ENTRIES}?token=stub-tok-read"), &[]).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(counted(&h), []);
}

#[tokio::test]
async fn bad_secret_does_no_database_work() {
    let h = closed().await;
    h.store.close().await;
    let status = get(&h, ENTRIES, &[("api-secret", WRONG_SHA1)]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(counted(&h), [(Some(PEER), AuthFailureKind::ApiSecret, 1)]);
}

/// The production router: the hook is mounted where it sees the client address, `verifyauth` counts a bad
/// credential although it answers 200, and a path no route serves counts nothing.
#[tokio::test]
async fn production_router_counts_bad_credentials_and_denials() {
    let h = closed().await;
    for switch in [
        Switch::Group(Group::V1),
        Switch::Flag(Flag::V1Verifyauth),
        Switch::Flag(Flag::V1ExperimentsTest),
    ] {
        h.state
            .legacy_flags()
            .set(switch, true, test_audit_context(), EpochMillis::new(T))
            .await
            .expect("switch");
    }
    let production =
        || try_router(h.state.clone(), ClientIpSource::ConnectInfo).expect("production router");

    let (status, _, _) = send(
        production(),
        "/api/v1/verifyauth",
        &[("api-secret", WRONG_SHA1)],
    )
    .await;
    assert_ok(status);
    let (status, _, body) = send(production(), "/api/v1/experiments/test", &[]).await;
    assert_v1_401(status, &body);
    let (status, _, _) = send(
        production(),
        "/api/v1/no-such-route",
        &[("api-secret", WRONG_SHA1)],
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    assert_eq!(
        counted(&h),
        [
            (Some(PEER), AuthFailureKind::ApiSecret, 1),
            (Some(PEER), AuthFailureKind::Denied, 1),
        ]
    );
}

#[tokio::test]
async fn failed_request_never_opens_a_write_transaction() {
    let h = closed().await;
    let rows_before = audit_row_count(&h).await;
    let path = h._dir.path().join(DATABASE_FILE_NAME);
    let mut writer = SqliteConnection::connect_with(&sqlite_connect_options(&path))
        .await
        .expect("second connection");
    sqlx::query("BEGIN IMMEDIATE")
        .execute(&mut writer)
        .await
        .expect("hold the write lock");

    // A write on the request path would wait for the lock (busy timeout 5 s).
    let within = Duration::from_secs(1);
    for _ in 0..20 {
        let bad_secret = get(&h, ENTRIES, &[("api-secret", WRONG_SHA1)]);
        let status = tokio::time::timeout(within, bad_secret)
            .await
            .expect("fast");
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let uri = format!("{ENTRIES}?token=stub-wrong");
        let status = tokio::time::timeout(within, get(&h, &uri, &[]))
            .await
            .expect("fast");
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let status = tokio::time::timeout(within, get(&h, ENTRIES, &[]))
            .await
            .expect("fast");
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    // A write spawned off the request path would be stuck holding a pool connection.
    let pool = h.store.pool();
    tokio::time::timeout(within, async {
        while pool.num_idle() != usize::try_from(pool.size()).expect("pool size") {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("no connection stays checked out");

    sqlx::query("ROLLBACK")
        .execute(&mut writer)
        .await
        .expect("release");
    writer.close().await.expect("close");
    assert_eq!(audit_row_count(&h).await, rows_before);
    assert_eq!(
        counted(&h),
        [
            (Some(PEER), AuthFailureKind::ApiSecret, 20),
            (Some(PEER), AuthFailureKind::Denied, 20),
            (Some(PEER), AuthFailureKind::Token, 20),
        ]
    );
}

#[tokio::test]
async fn repeated_failures_give_one_row_per_window_with_count() {
    let mut h = closed().await;
    let clock = Clock::fixed(EpochMillis::new(T));
    h.state.auth_failures = FailedAuthRecorder::new(clock.clone());
    for second in 0..5 {
        clock.set(EpochMillis::new(T + second * 1000));
        get(&h, ENTRIES, &[("api-secret", WRONG_SHA1)]).await;
    }
    clock.set(EpochMillis::new(T + 900_000));
    flush(&h).await;
    for _ in 0..2 {
        get(&h, ENTRIES, &[("api-secret", WRONG_SHA1)]).await;
    }
    flush(&h).await;
    // A window without failures adds no row.
    flush(&h).await;

    let row = |at: i64, count: &str, first_at: i64, last_at: i64| {
        [
            at.to_string(),
            "'anonymous'".to_owned(),
            "NULL".to_owned(),
            "'203.0.113.9'".to_owned(),
            "'auth_failed'".to_owned(),
            "NULL".to_owned(),
            "NULL".to_owned(),
            count.to_owned(),
            "'api_secret'".to_owned(),
            first_at.to_string(),
            last_at.to_string(),
        ]
        .to_vec()
    };
    assert_eq!(
        auth_failed_rows(&h).await,
        [
            row(T + 900_000, "5", T, T + 4000),
            row(T + 900_000, "2", T + 900_000, T + 900_000),
        ]
    );
}

#[tokio::test]
async fn presented_secrets_are_never_stored() {
    const TOKEN_MARKER: &str = "marker-query-token-486";
    const BEARER_MARKER: &str = "marker-bearer-486";
    const SECRET_MARKER: &str = "marker-api-secret-547";
    let mut h = closed().await;
    h.state.auth_failures = FailedAuthRecorder::new(Clock::fixed(EpochMillis::new(T)));
    let (logs, _guard) = capture_logs_with(EnvFilter::new("trace"));

    get(&h, ENTRIES, &[("api-secret", WRONG_SHA1)]).await;
    // The real secret, presented through the source that is turned off.
    get(&h, &format!("{ENTRIES}?secret={S32_SHA1}"), &[]).await;
    get(&h, &format!("{ENTRIES}?token={TOKEN_MARKER}"), &[]).await;
    let bearer = format!("Bearer {BEARER_MARKER}");
    get(&h, ENTRIES, &[("authorization", &bearer)]).await;
    get(&h, "/api/v3/entries", &[("authorization", &bearer)]).await;
    get(&h, ENTRIES, &[]).await;
    // A wrong secret next to a valid token (#547).
    get(
        &h,
        &format!("{ENTRIES}?token=stub-tok-read"),
        &[("api-secret", SECRET_MARKER)],
    )
    .await;
    flush(&h).await;

    // The rows hold exactly this: nothing of a presented value, not even a prefix or a length.
    let row = |count: &str, target: &str| {
        [
            T.to_string(),
            "'anonymous'".to_owned(),
            "NULL".to_owned(),
            "'203.0.113.9'".to_owned(),
            "'auth_failed'".to_owned(),
            "NULL".to_owned(),
            "NULL".to_owned(),
            count.to_owned(),
            target.to_owned(),
            T.to_string(),
            T.to_string(),
        ]
        .to_vec()
    };
    let mut rows = auth_failed_rows(&h).await;
    rows.sort();
    assert_eq!(
        rows,
        [
            row("1", "'denied'"),
            row("3", "'api_secret'"),
            row("3", "'token'"),
        ]
    );

    let stored = rows.concat().join("|");
    let text = logs.text();
    for haystack in [stored.as_str(), text.as_str()] {
        assert_no_secret_material(haystack);
        for marker in [
            WRONG_SHA1,
            TOKEN_MARKER,
            BEARER_MARKER,
            SECRET_MARKER,
            "stub-tok-read",
        ] {
            let hex: String = marker.bytes().map(|b| format!("{b:02x}")).collect();
            for needle in [
                marker.to_owned(),
                marker.to_uppercase(),
                hex.to_uppercase(),
                hex,
            ] {
                assert!(!haystack.contains(&needle), "leaked {needle} in {haystack}");
            }
        }
    }
}

const DISABLED: &str = "legacy credential source is disabled";
const OTHER_PEER: IpAddr = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 7));

/// A v1 site with both API secret sources turned off.
async fn sources_off() -> Harness {
    Harness::new(
        PublicRead::Off,
        FlagsOn {
            header: false,
            query: false,
            group: true,
        },
    )
    .await
}

async fn get_from(h: &Harness, peer: IpAddr, uri: &str, headers: &[(&str, &str)]) -> StatusCode {
    app(h)
        .oneshot(request_from(peer, uri, headers))
        .await
        .expect("oneshot")
        .status()
}

/// `(level, flag id)` of each disabled-source line, in log order.
fn disabled_lines(text: &str) -> Vec<(&'static str, &'static str)> {
    text.lines()
        .filter(|line| line.contains(DISABLED))
        .map(|line| {
            let level = if line.contains(" WARN ") {
                "WARN"
            } else if line.contains("DEBUG ") {
                "DEBUG"
            } else {
                "other"
            };
            let flag = if line.contains("api-secret.header") {
                "api-secret.header"
            } else if line.contains("api-secret.query") {
                "api-secret.query"
            } else {
                "other"
            };
            (level, flag)
        })
        .collect()
}

const HEADER_WARN: (&str, &str) = ("WARN", "api-secret.header");
const HEADER_DEBUG: (&str, &str) = ("DEBUG", "api-secret.header");
const QUERY_WARN: (&str, &str) = ("WARN", "api-secret.query");

#[tokio::test]
async fn disabled_source_warns_once_per_client_in_a_window() {
    let h = sources_off().await;
    let (buf, _guard) = capture_logs_with(EnvFilter::new("debug"));
    for _ in 0..3 {
        let status = get(&h, ENTRIES, &[("api-secret", S32_SHA1)]).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    assert_eq!(
        disabled_lines(&buf.text()),
        [HEADER_WARN, HEADER_DEBUG, HEADER_DEBUG]
    );
    // The log is quieter, the audit count is not: every request is still counted.
    assert_eq!(counted(&h), [(Some(PEER), AuthFailureKind::ApiSecret, 3)]);
}

#[tokio::test]
async fn disabled_source_warns_again_after_the_window() {
    let h = sources_off().await;
    let (buf, _guard) = capture_logs_with(EnvFilter::new("debug"));
    get(&h, ENTRIES, &[("api-secret", S32_SHA1)]).await;
    get(&h, ENTRIES, &[("api-secret", S32_SHA1)]).await;
    // What the flush task does when a window ends.
    h.state.auth_failures.drain();
    get(&h, ENTRIES, &[("api-secret", S32_SHA1)]).await;
    assert_eq!(
        disabled_lines(&buf.text()),
        [HEADER_WARN, HEADER_DEBUG, HEADER_WARN]
    );
}

#[tokio::test]
async fn disabled_source_warns_per_client() {
    let h = sources_off().await;
    let (buf, _guard) = capture_logs_with(EnvFilter::new("debug"));
    get_from(&h, PEER, ENTRIES, &[("api-secret", S32_SHA1)]).await;
    get_from(&h, OTHER_PEER, ENTRIES, &[("api-secret", S32_SHA1)]).await;
    get_from(&h, PEER, ENTRIES, &[("api-secret", S32_SHA1)]).await;
    get_from(&h, OTHER_PEER, ENTRIES, &[("api-secret", S32_SHA1)]).await;
    let text = buf.text();
    assert_eq!(
        disabled_lines(&text),
        [HEADER_WARN, HEADER_WARN, HEADER_DEBUG, HEADER_DEBUG]
    );
    // The warning names the client through the request span, so the owner can tell which device it is.
    let warns: Vec<&str> = text
        .lines()
        .filter(|line| line.contains(DISABLED) && line.contains(" WARN "))
        .collect();
    assert_eq!(warns.len(), 2, "{text}");
    assert!(warns[0].contains(&format!("client_ip={PEER}")), "{text}");
    assert!(
        warns[1].contains(&format!("client_ip={OTHER_PEER}")),
        "{text}"
    );
}

#[tokio::test]
async fn disabled_source_warns_per_source() {
    let h = sources_off().await;
    let (buf, _guard) = capture_logs_with(EnvFilter::new("debug"));
    get(&h, &format!("{ENTRIES}?secret={S32_SHA1}"), &[]).await;
    get(&h, ENTRIES, &[("api-secret", S32_SHA1)]).await;
    assert_eq!(disabled_lines(&buf.text()), [QUERY_WARN, HEADER_WARN]);
}

#[tokio::test]
async fn disabled_source_log_never_contains_the_secret() {
    let h = sources_off().await;
    let (buf, _guard) = capture_logs_with(EnvFilter::new("trace"));
    for value in [S32, S32_SHA1, WRONG_SHA1] {
        get(&h, &format!("{ENTRIES}?secret={value}"), &[]).await;
        get(&h, ENTRIES, &[("api-secret", value)]).await;
        get_from(&h, OTHER_PEER, &format!("{ENTRIES}?secret={value}"), &[]).await;
    }
    let text = buf.text();
    assert_eq!(text.matches(DISABLED).count(), 9, "{text}");
    for needle in [S32, S32_SHA1, WRONG_SHA1, "secret="] {
        assert!(!text.contains(needle), "leaked {needle} in {text}");
    }
}

#[tokio::test]
async fn disabled_source_ignores_forwarding_headers_by_default() {
    let h = sources_off().await;
    let (buf, _guard) = capture_logs_with(EnvFilter::new("debug"));
    for forwarded in ["192.0.2.1", "192.0.2.2"] {
        get(
            &h,
            ENTRIES,
            &[("api-secret", S32_SHA1), ("x-forwarded-for", forwarded)],
        )
        .await;
    }
    assert_eq!(disabled_lines(&buf.text()), [HEADER_WARN, HEADER_DEBUG]);
}
