//! Router tests for the v1 credential checks through the production router and `legacy_routes`.
//! Tokens resolve through the `cfg(test)` stub table until access-token lookup lands (#146).
#![allow(
    clippy::expect_used,
    reason = "helpers outside #[test] fns; a failed expectation fails the test"
)]

use std::collections::HashMap;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use t1scout_core::audit::test_audit_context;
use t1scout_core::auth::{Permission, PermissionSet};
use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::time::EpochMillis;
use t1scout_nightscout::legacy::{Flag, Group, Switch};
use tempfile::TempDir;
use tower::ServiceExt;

use crate::auth::resolve::StubTable;
use crate::auth::secret::test_values::{S32, S32_SHA1};
use crate::auth::tests::{T, V1_401, V1_500, perms, role_with_token};
use crate::auth::{ApiSecretState, CredentialResolver, bootstrap_api_secret, env_input, test_mac};
use crate::config::DATABASE_FILE_NAME;
use crate::store::Store;
use crate::{AppState, ClientIpSource, try_router};

const VERIFYAUTH: &str = "/api/v1/verifyauth";
const EXPERIMENTS: &str = "/api/v1/experiments/test";
const UNKNOWN: &str = "/api/v1/no-such-route";
const V1_JSON: &str = "application/json; charset=utf-8";
const SECRET_ALL_TRUE: &str = r#"{"status":200,"message":{"canRead":true,"canWrite":true,"isAdmin":true,"message":"OK","rolefound":"NOTFOUND","permissions":"ROLE"}}"#;

const G2_READS: [Permission; 8] = [
    Permission::EntriesRead,
    Permission::TreatmentsRead,
    Permission::DevicestatusRead,
    Permission::ProfileRead,
    Permission::FoodRead,
    Permission::ActivityRead,
    Permission::AppSettingsRead,
    Permission::StatusRead,
];

struct Env {
    _dir: TempDir,
    store: Store,
    state: AppState,
    r_reads: CoreId,
}

struct Answer {
    status: StatusCode,
    content_type: Option<String>,
    body: String,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).expect("JSON body")
    }
}

/// Which switches a test starts with. `endpoints`: group `v1` and both endpoint flags.
struct Start {
    endpoints: bool,
    header: bool,
    public_read: bool,
}

const SERVED: Start = Start {
    endpoints: true,
    header: true,
    public_read: false,
};

impl Env {
    async fn new(start: Start) -> Self {
        let dir = TempDir::new().expect("temp dir");
        let store = Store::open(&dir.path().join(DATABASE_FILE_NAME))
            .await
            .expect("store");
        let ids = IdSource::sequence(T as u64, 1);
        let pool = store.pool();
        let (r_reads, t_reads) = role_with_token(pool, &ids, "reads", perms(&G2_READS)).await;
        let (_, t_entries) =
            role_with_token(pool, &ids, "entries", perms(&[Permission::EntriesRead])).await;
        let (_, t_none) = role_with_token(pool, &ids, "none", PermissionSet::empty()).await;
        let (_, t_admin) =
            role_with_token(pool, &ids, "admin", PermissionSet::nightscout_admin()).await;
        let access = HashMap::from([
            ("stub-tok-reads".to_owned(), t_reads),
            ("stub-tok-entries".to_owned(), t_entries),
            ("stub-tok-none".to_owned(), t_none),
            ("stub-tok-admin".to_owned(), t_admin),
        ]);

        let api_secret = bootstrap_api_secret(
            &store,
            &test_mac(1),
            Some(env_input(S32).await),
            EpochMillis::new(T),
        )
        .await
        .expect("bootstrap secret");
        let state = AppState::load(
            store.clone(),
            test_mac(1),
            ApiSecretState::none(),
            std::sync::Arc::new(t1scout_core::clock::DriftWarner::new()),
            None,
            t1scout_core::time::EpochMillis::new(1_768_464_000_000),
        )
        .await
        .expect("flags")
        .with_auth(
            CredentialResolver::with_stubs(
                test_mac(1),
                api_secret,
                StubTable::new(access, HashMap::new()),
            ),
            start.public_read.then_some(r_reads),
        );
        let env = Self {
            _dir: dir,
            store,
            state,
            r_reads,
        };
        env.set(Switch::Group(Group::V1), true).await;
        env.set(Switch::Group(Group::ApiSecret), true).await;
        env.set(Switch::Flag(Flag::V1Verifyauth), start.endpoints)
            .await;
        env.set(Switch::Flag(Flag::V1ExperimentsTest), start.endpoints)
            .await;
        env.set(Switch::Flag(Flag::ApiSecretHeader), start.header)
            .await;
        env
    }

    async fn set(&self, switch: Switch, on: bool) {
        self.state
            .legacy_flags()
            .set(switch, on, test_audit_context(), EpochMillis::new(T))
            .await
            .expect("set switch");
    }

    async fn get(&self, uri: &str, headers: &[(&str, &str)]) -> Answer {
        let app =
            try_router(self.state.clone(), ClientIpSource::ConnectInfo).expect("production router");
        let mut builder = Request::builder().uri(uri);
        for (name, value) in headers {
            builder = builder.header(*name, *value);
        }
        let response = app
            .oneshot(builder.body(Body::empty()).expect("request"))
            .await
            .expect("oneshot");
        let status = response.status();
        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .map(|v| v.to_str().expect("ascii").to_owned());
        let bytes = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();
        Answer {
            status,
            content_type,
            body: String::from_utf8(bytes.to_vec()).expect("utf8"),
        }
    }
}

fn verify_message(
    read: bool,
    write: bool,
    admin: bool,
    text: &str,
    role: &str,
    source: &str,
) -> Value {
    json!({
        "status": 200,
        "message": {
            "canRead": read,
            "canWrite": write,
            "isAdmin": admin,
            "message": text,
            "rolefound": role,
            "permissions": source,
        },
    })
}

fn assert_verify(answer: &Answer, expected: Value) {
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    assert_eq!(answer.content_type.as_deref(), Some(V1_JSON));
    assert_eq!(answer.json(), expected);
}

fn assert_experiments_ok(answer: &Answer) {
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    assert_eq!(answer.content_type.as_deref(), Some(V1_JSON));
    assert_eq!(answer.body, r#"{"status":"ok"}"#);
}

fn assert_v1_401(answer: &Answer) {
    assert_eq!(answer.status, StatusCode::UNAUTHORIZED);
    assert_eq!(answer.content_type.as_deref(), Some(V1_JSON));
    assert_eq!(answer.body, V1_401);
}

fn assert_v1_500(answer: &Answer) {
    assert_eq!(answer.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(answer.body, V1_500);
}

fn assert_same(left: &Answer, right: &Answer) {
    assert_eq!(left.status, right.status);
    assert_eq!(left.content_type, right.content_type);
    assert_eq!(left.body, right.body);
}

#[tokio::test]
async fn endpoint_flags_off_answer_like_an_unknown_route() {
    let env = Env::new(Start {
        endpoints: false,
        ..SERVED
    })
    .await;
    let unknown = env.get(UNKNOWN, &[("api-secret", S32_SHA1)]).await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    for path in [VERIFYAUTH, EXPERIMENTS] {
        assert_same(&env.get(path, &[("api-secret", S32_SHA1)]).await, &unknown);
    }
    env.set(Switch::Flag(Flag::V1Verifyauth), true).await;
    assert_eq!(env.get(VERIFYAUTH, &[]).await.status, StatusCode::OK);
    assert_same(&env.get(EXPERIMENTS, &[]).await, &unknown);
}

#[tokio::test]
async fn auth_v1_012_api_secret_is_all_true() {
    let env = Env::new(SERVED).await;
    let answer = env.get(VERIFYAUTH, &[("api-secret", S32_SHA1)]).await;
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(answer.content_type.as_deref(), Some(V1_JSON));
    assert_eq!(answer.body, SECRET_ALL_TRUE);
}

#[tokio::test]
async fn auth_v1_012_token_with_every_read_is_found() {
    let env = Env::new(SERVED).await;
    let answer = env
        .get(&format!("{VERIFYAUTH}?token=stub-tok-reads"), &[])
        .await;
    assert_verify(
        &answer,
        verify_message(true, false, false, "OK", "FOUND", "ROLE"),
    );
}

#[tokio::test]
async fn auth_perm_003_token_with_entries_read_only_cannot_read() {
    let env = Env::new(SERVED).await;
    let answer = env
        .get(&format!("{VERIFYAUTH}?token=stub-tok-entries"), &[])
        .await;
    assert_verify(
        &answer,
        verify_message(false, false, false, "UNAUTHORIZED", "FOUND", "ROLE"),
    );
}

#[tokio::test]
async fn token_with_every_nightscout_permission_is_all_true() {
    let env = Env::new(SERVED).await;
    let answer = env
        .get(&format!("{VERIFYAUTH}?token=stub-tok-admin"), &[])
        .await;
    assert_verify(
        &answer,
        verify_message(true, true, true, "OK", "FOUND", "ROLE"),
    );
}

#[tokio::test]
async fn no_credential_with_public_read_off_is_default_all_false() {
    let env = Env::new(SERVED).await;
    let answer = env.get(VERIFYAUTH, &[]).await;
    assert_verify(
        &answer,
        verify_message(false, false, false, "UNAUTHORIZED", "NOTFOUND", "DEFAULT"),
    );
}

#[tokio::test]
async fn no_credential_with_public_read_of_every_read_can_read_but_is_unauthorized() {
    let env = Env::new(Start {
        public_read: true,
        ..SERVED
    })
    .await;
    let answer = env.get(VERIFYAUTH, &[]).await;
    assert_verify(
        &answer,
        verify_message(true, false, false, "UNAUTHORIZED", "NOTFOUND", "DEFAULT"),
    );
}

#[tokio::test]
async fn bad_credential_is_role_all_false_and_still_200() {
    let env = Env::new(Start {
        public_read: true,
        ..SERVED
    })
    .await;
    let expected = verify_message(false, false, false, "UNAUTHORIZED", "NOTFOUND", "ROLE");
    assert_verify(
        &env.get(&format!("{VERIFYAUTH}?token=stub-wrong"), &[])
            .await,
        expected.clone(),
    );
    assert_verify(
        &env.get(VERIFYAUTH, &[("api-secret", "wrong-secret")]).await,
        expected,
    );
}

#[tokio::test]
async fn disabled_header_source_counts_as_a_failed_credential_until_turned_on() {
    let env = Env::new(Start {
        header: false,
        ..SERVED
    })
    .await;
    let secret = [("api-secret", S32_SHA1)];
    assert_verify(
        &env.get(VERIFYAUTH, &secret).await,
        verify_message(false, false, false, "UNAUTHORIZED", "NOTFOUND", "ROLE"),
    );
    assert_v1_401(&env.get(EXPERIMENTS, &secret).await);

    env.set(Switch::Flag(Flag::ApiSecretHeader), true).await;
    assert_eq!(env.get(VERIFYAUTH, &secret).await.body, SECRET_ALL_TRUE);
    assert_experiments_ok(&env.get(EXPERIMENTS, &secret).await);
}

#[tokio::test]
async fn raw_access_token_in_the_api_secret_header_is_a_token() {
    let env = Env::new(SERVED).await;
    let header = [("api-secret", "stub-tok-reads")];
    assert_verify(
        &env.get(VERIFYAUTH, &header).await,
        verify_message(true, false, false, "OK", "FOUND", "ROLE"),
    );
    assert_experiments_ok(&env.get(EXPERIMENTS, &header).await);
}

#[tokio::test]
async fn auth_v1_020_experiments_test_secret_is_ok() {
    let env = Env::new(SERVED).await;
    assert_experiments_ok(&env.get(EXPERIMENTS, &[("api-secret", S32_SHA1)]).await);
}

/// ADR 0005 §6: any resolved credential passes; Nightscout would answer 401 here.
#[tokio::test]
async fn experiments_test_accepts_a_token_without_roles() {
    let env = Env::new(SERVED).await;
    assert_experiments_ok(
        &env.get(&format!("{EXPERIMENTS}?token=stub-tok-none"), &[])
            .await,
    );
}

#[tokio::test]
async fn auth_v1_020_experiments_test_refuses_anonymous_with_the_v1_401() {
    let env = Env::new(Start {
        public_read: true,
        ..SERVED
    })
    .await;
    assert_v1_401(&env.get(EXPERIMENTS, &[]).await);
}

#[tokio::test]
async fn auth_v1_020_experiments_test_refuses_a_bad_credential() {
    let env = Env::new(SERVED).await;
    assert_v1_401(
        &env.get(EXPERIMENTS, &[("api-secret", "wrong-secret")])
            .await,
    );
    assert_v1_401(
        &env.get(&format!("{EXPERIMENTS}?token=stub-wrong"), &[])
            .await,
    );
}

#[tokio::test]
async fn corrupt_token_permission_is_500_on_both_endpoints() {
    let env = Env::new(SERVED).await;
    let mut conn = env.store.pool().acquire().await.expect("acquire");
    sqlx::query("PRAGMA ignore_check_constraints = ON")
        .execute(&mut *conn)
        .await
        .expect("ignore checks");
    sqlx::query(
        "UPDATE role_permissions SET permission = 'entries:fly' \
         WHERE role_id = ?1 AND permission = 'entries:read'",
    )
    .bind(env.r_reads.as_bytes().to_vec())
    .execute(&mut *conn)
    .await
    .expect("corrupt");
    drop(conn);
    for path in [VERIFYAUTH, EXPERIMENTS] {
        let answer = env.get(&format!("{path}?token=stub-tok-reads"), &[]).await;
        assert_v1_500(&answer);
        assert!(!answer.body.contains("entries:fly"));
    }
}

#[tokio::test]
async fn closed_pool_is_500_on_both_endpoints() {
    let env = Env::new(SERVED).await;
    env.store.close().await;
    for path in [VERIFYAUTH, EXPERIMENTS] {
        assert_v1_500(&env.get(&format!("{path}?token=stub-tok-reads"), &[]).await);
    }
}

#[tokio::test]
async fn json_suffix_answers_like_the_plain_path() {
    let env = Env::new(SERVED).await;
    for headers in [&[][..], &[("api-secret", S32_SHA1)][..]] {
        assert_same(
            &env.get("/api/v1/verifyauth.json", headers).await,
            &env.get(VERIFYAUTH, headers).await,
        );
    }
}
