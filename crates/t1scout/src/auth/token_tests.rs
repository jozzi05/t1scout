//! Router tests for access tokens (#146) against the real resolver: tokens are created with the core service
//! and looked up in the database, never stubbed.

use std::path::PathBuf;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use secrecy::{ExposeSecret, SecretString};
use sha1::{Digest, Sha1};
use t1scout_core::audit::{Actor, AuditContext, test_audit_context};
use t1scout_core::auth::{
    Origin, Permission, PermissionSet, RoleName, TokenName, create_role, create_token, delete_role,
    revoke_token,
};
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::db::{WriteTx, sqlite_connect_options, sqlite_pool_options};
use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::test_db::capture_logs_with;
use t1scout_core::time::EpochMillis;
use t1scout_nightscout::legacy::{Flag, Group, Switch};
use tempfile::TempDir;
use tower::ServiceExt;
use tracing_subscriber::EnvFilter;

use super::tests::{V1_401, V1_500, V3_BAD, test_router};
use super::{ApiSecretState, CredentialResolver, generate_token, test_mac, token_tags};
use crate::AppState;
use crate::config::DATABASE_FILE_NAME;
use crate::store::Store;

const T: i64 = 1_768_464_000_000;
const ENTRIES: &str = "/api/v1/entries";

fn system() -> AuditContext {
    AuditContext {
        actor: Actor::System,
        client_ip: None,
    }
}

struct H {
    _dir: TempDir,
    path: PathBuf,
    store: Store,
    state: AppState,
    ids: IdSource,
}

impl H {
    /// Roles `read` (entries:read), `create` (entries:create), `empty`; the `api-secret` header is served when
    /// `header` is true.
    async fn new(header: bool) -> Self {
        let dir = TempDir::new().expect("temp dir");
        let path = dir.path().join(DATABASE_FILE_NAME);
        let store = Store::open(&path).await.expect("store");
        let ids = IdSource::sequence(T as u64, 1);
        for (name, permissions) in [
            ("read", vec![Permission::EntriesRead]),
            ("create", vec![Permission::EntriesCreate]),
            ("empty", vec![]),
        ] {
            let mut tx = WriteTx::begin_for_tests(store.pool(), ChangeFeed::new())
                .await
                .expect("begin");
            create_role(
                &mut tx,
                &ids,
                RoleName::new(name.to_owned()).expect("name"),
                Origin::T1scout,
                None,
                None,
                permissions
                    .into_iter()
                    .fold(PermissionSet::empty(), PermissionSet::with),
            )
            .await
            .expect("role");
            tx.commit().await.expect("commit");
        }
        let state = AppState::load(
            store.clone(),
            test_mac(1),
            ApiSecretState::none(),
            std::sync::Arc::new(t1scout_core::clock::DriftWarner::new()),
        )
        .await
        .expect("flags");
        let at = EpochMillis::new(T);
        for (switch, on) in [
            (Switch::Group(Group::ApiSecret), true),
            (Switch::Flag(Flag::ApiSecretHeader), header),
        ] {
            state
                .legacy_flags()
                .set(switch, on, test_audit_context(), at)
                .await
                .expect("flag");
        }
        let state = state.with_auth(
            CredentialResolver::new(test_mac(1), ApiSecretState::none()),
            None,
        );
        Self {
            _dir: dir,
            path,
            store,
            state,
            ids,
        }
    }

    /// A generated token for `name` with `roles`, created like the CLI does (actor system).
    async fn token(&self, name: &str, roles: &[&str]) -> (SecretString, CoreId) {
        let name = TokenName::new(name.to_owned()).expect("name");
        let token = generate_token(&name).expect("generate");
        let roles: Vec<RoleName> = roles
            .iter()
            .map(|r| RoleName::new((*r).to_owned()).expect("role"))
            .collect();
        let mut tx = WriteTx::begin(
            self.store.pool(),
            self.store.change_feed(),
            system(),
            EpochMillis::new(T),
        )
        .await
        .expect("begin");
        let created = create_token(
            &mut tx,
            &self.ids,
            name,
            None,
            &token_tags(&test_mac(1), &token),
            &roles,
        )
        .await
        .expect("create_token");
        tx.commit().await.expect("commit");
        (token, created.id)
    }

    async fn send(
        &self,
        method: &str,
        uri: &str,
        headers: &[(&str, &str)],
    ) -> (StatusCode, String) {
        let mut builder = Request::builder().method(method).uri(uri);
        for (k, v) in headers {
            builder = builder.header(*k, *v);
        }
        let response = test_router(self.state.clone())
            .oneshot(builder.body(Body::empty()).expect("req"))
            .await
            .expect("oneshot");
        let status = response.status();
        let bytes = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();
        (status, String::from_utf8(bytes.to_vec()).expect("utf8"))
    }

    async fn get(&self, uri: &str, headers: &[(&str, &str)]) -> (StatusCode, String) {
        self.send("GET", uri, headers).await
    }
}

fn sha1_hex(token: &SecretString) -> String {
    let digest = Sha1::digest(token.expose_secret().as_bytes());
    let mut buf = [0_u8; 40];
    base16ct::lower::encode_str(&digest, &mut buf)
        .expect("hex")
        .to_owned()
}

fn secret_part(token: &SecretString) -> String {
    let (_, secret) = token.expose_secret().rsplit_once('-').expect("dash");
    secret.to_owned()
}

fn assert_401(result: (StatusCode, String), what: &str) {
    assert_eq!(result.0, StatusCode::UNAUTHORIZED, "{what}");
    assert_eq!(result.1, V1_401, "{what}");
}

fn assert_200(result: (StatusCode, String), what: &str) {
    assert_eq!(result.0, StatusCode::OK, "{what}: {}", result.1);
}

#[tokio::test]
async fn query_token_resolves_with_exactly_its_roles() {
    let h = H::new(true).await;
    let (token, _) = h.token("Kitchen Reader", &["read"]).await;
    let uri = format!("{ENTRIES}?token={}", token.expose_secret());
    assert_200(h.get(&uri, &[]).await, "read");
    assert_401(h.send("POST", &uri, &[]).await, "no entries:create");
}

#[tokio::test]
async fn api_secret_header_takes_the_raw_token_and_its_lower_case_sha1() {
    let h = H::new(true).await;
    let (token, _) = h.token("phone", &["read"]).await;
    let sha1 = sha1_hex(&token);
    assert_200(
        h.get(ENTRIES, &[("api-secret", token.expose_secret())])
            .await,
        "raw",
    );
    assert_200(h.get(ENTRIES, &[("api-secret", &sha1)]).await, "sha1");
    assert_200(
        h.get(&format!("{ENTRIES}?token={sha1}"), &[]).await,
        "sha1 query",
    );
    assert_401(
        h.get(ENTRIES, &[("api-secret", &sha1.to_uppercase())])
            .await,
        "upper-case sha1 (Nightscout compares lower case)",
    );
}

#[tokio::test]
async fn the_name_part_is_ignored_like_nightscouts_last_part_rule() {
    let h = H::new(true).await;
    let (token, _) = h.token("phone", &["read"]).await;
    let secret = secret_part(&token);
    for value in [
        format!("token%3D{}", token.expose_secret()),
        format!("renamed-{secret}"),
        secret.clone(),
    ] {
        assert_200(
            h.get(&format!("{ENTRIES}?token={value}"), &[]).await,
            &value,
        );
    }
    let (forty, _) = h.token("abcdefg", &["read"]).await;
    assert_eq!(forty.expose_secret().len(), 40);
    assert_200(
        h.get(ENTRIES, &[("api-secret", forty.expose_secret())])
            .await,
        "40-character raw token",
    );
}

#[tokio::test]
async fn near_misses_do_not_resolve() {
    let h = H::new(true).await;
    let (token, _) = h.token("phone", &["read"]).await;
    let value = token.expose_secret();
    let flipped_last = if value.ends_with('0') { '1' } else { '0' };
    let wrong = format!("{}{flipped_last}", &value[..value.len() - 1]);
    let sha1 = sha1_hex(&token);
    for presented in [
        wrong,
        sha1[..16].to_owned(),
        sha1[..39].to_owned(),
        value[..value.len() - 1].to_owned(),
        format!("{value}0"),
    ] {
        assert_401(
            h.get(&format!("{ENTRIES}?token={presented}"), &[]).await,
            &presented,
        );
    }
}

#[tokio::test]
async fn a_secret_part_that_is_not_32_characters_is_not_looked_up() {
    let h = H::new(true).await;
    h.store.close().await;
    let short = format!("{ENTRIES}?token=phone-{}", "a".repeat(31));
    let long = format!("{ENTRIES}?token=phone-{}", "a".repeat(33));
    assert_401(h.get(&short, &[]).await, "31 characters, no query");
    assert_401(h.get(&long, &[]).await, "33 characters, no query");
    let looked_up = h
        .get(&format!("{ENTRIES}?token=phone-{}", "a".repeat(32)), &[])
        .await;
    assert_eq!(
        looked_up,
        (StatusCode::INTERNAL_SERVER_ERROR, V1_500.to_owned())
    );
}

#[tokio::test]
async fn arrays_and_duplicates_with_a_valid_token_do_not_resolve() {
    let h = H::new(true).await;
    let (token, _) = h.token("phone", &["read"]).await;
    let value = token.expose_secret();
    for uri in [
        format!("{ENTRIES}?token={value}&token={value}"),
        format!("{ENTRIES}?token[]={value}"),
        format!("{ENTRIES}?token[0]={value}"),
    ] {
        assert_401(h.get(&uri, &[]).await, &uri);
    }
    assert_401(
        h.get(ENTRIES, &[("api-secret", value), ("api-secret", value)])
            .await,
        "two api-secret headers",
    );
}

#[tokio::test]
async fn bearer_is_never_looked_up_as_an_access_token() {
    let h = H::new(true).await;
    let (token, _) = h.token("phone", &["read"]).await;
    let bearer = format!("Bearer {}", token.expose_secret());
    let sha1 = sha1_hex(&token);
    assert_401(
        h.get(ENTRIES, &[("authorization", &bearer)]).await,
        "bearer alone",
    );
    assert_200(
        h.get(
            ENTRIES,
            &[("authorization", &bearer), ("api-secret", &sha1)],
        )
        .await,
        "bearer falls back to api-secret",
    );
    assert_401(
        h.get(
            &format!("{ENTRIES}?token={}", token.expose_secret()),
            &[("authorization", &bearer)],
        )
        .await,
        "bearer blocks ?token=",
    );
    assert_eq!(
        h.get("/api/v3/entries", &[("authorization", &bearer)])
            .await,
        (StatusCode::UNAUTHORIZED, V3_BAD.to_owned())
    );
}

#[tokio::test]
async fn a_disabled_api_secret_header_does_not_take_tokens() {
    let h = H::new(false).await;
    let (token, _) = h.token("phone", &["read"]).await;
    assert_401(
        h.get(ENTRIES, &[("api-secret", token.expose_secret())])
            .await,
        "raw",
    );
    assert_401(
        h.get(ENTRIES, &[("api-secret", &sha1_hex(&token))]).await,
        "sha1",
    );
    assert_200(
        h.get(&format!("{ENTRIES}?token={}", token.expose_secret()), &[])
            .await,
        "query token still works",
    );
}

#[tokio::test]
async fn permissions_are_the_union_of_the_roles_and_follow_role_deletes() {
    let h = H::new(true).await;
    let (both, _) = h.token("both", &["read", "create"]).await;
    let (only_create, _) = h.token("create", &["create"]).await;
    let (empty, _) = h.token("empty", &["empty"]).await;
    let uri = |t: &SecretString| format!("{ENTRIES}?token={}", t.expose_secret());
    assert_200(h.send("POST", &uri(&both), &[]).await, "read + create");
    assert_401(
        h.send("POST", &uri(&only_create), &[]).await,
        "v1 write needs read",
    );
    assert_401(h.get(&uri(&empty), &[]).await, "role with no permissions");

    let mut tx = WriteTx::begin_for_tests(h.store.pool(), ChangeFeed::new())
        .await
        .expect("begin");
    let read_id: CoreId = sqlx::query_scalar("SELECT id FROM roles WHERE name = 'read'")
        .fetch_one(&mut *tx)
        .await
        .expect("role id");
    delete_role(&mut tx, read_id).await.expect("delete");
    tx.commit().await.expect("commit");
    assert_401(h.get(&uri(&both), &[]).await, "read role deleted");
}

#[tokio::test]
async fn a_token_revoked_by_another_process_is_rejected_on_the_next_request() {
    let h = H::new(true).await;
    let (token, id) = h.token("phone", &["read"]).await;
    let uri = format!("{ENTRIES}?token={}", token.expose_secret());
    assert_200(h.get(&uri, &[]).await, "before revoke");

    let other = sqlite_pool_options()
        .connect_with(sqlite_connect_options(&h.path))
        .await
        .expect("second pool");
    let mut tx = WriteTx::begin(&other, ChangeFeed::new(), system(), EpochMillis::new(T))
        .await
        .expect("begin");
    revoke_token(&mut tx, id).await.expect("revoke");
    tx.commit().await.expect("commit");
    other.close().await;

    assert_401(h.get(&uri, &[]).await, "after revoke");
    assert_401(
        h.get(ENTRIES, &[("api-secret", &sha1_hex(&token))]).await,
        "sha1 after revoke",
    );
}

#[tokio::test]
async fn token_text_never_reaches_logs_or_the_database() {
    let h = H::new(true).await;
    let (buf, guard) = capture_logs_with(EnvFilter::new("trace"));
    let (token, _) = h.token("phone", &["read"]).await;
    let value = token.expose_secret().to_owned();
    let wrong = format!("phone-{}", "f".repeat(32));
    let _ = h.get(&format!("{ENTRIES}?token={value}"), &[]).await;
    let _ = h.get(ENTRIES, &[("api-secret", &sha1_hex(&token))]).await;
    let _ = h.get(&format!("{ENTRIES}?token={wrong}"), &[]).await;
    drop(guard);
    let sha1 = sha1_hex(&token);
    let secret = secret_part(&token);
    let logs = buf.text();
    for needle in [&value, &secret, &sha1, &wrong] {
        assert!(!logs.contains(needle.as_str()), "leaked {needle} in logs");
    }

    h.store.close().await;
    let raw_sha1 = Sha1::digest(value.as_bytes());
    let needles: [&[u8]; 4] = [
        value.as_bytes(),
        secret.as_bytes(),
        sha1.as_bytes(),
        &raw_sha1,
    ];
    let mut scanned = 0;
    for suffix in ["", "-wal"] {
        let path = PathBuf::from(format!("{}{suffix}", h.path.display()));
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        scanned += bytes.len();
        for needle in needles {
            assert!(
                !bytes.windows(needle.len()).any(|w| w == needle),
                "{} holds token material",
                path.display()
            );
        }
    }
    assert!(scanned > 0, "database files were read");
}
