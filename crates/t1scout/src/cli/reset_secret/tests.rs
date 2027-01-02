//! Handler tests for `t1scout admin reset-secret` against a real database: the new secret replaces the old one
//! after a restart, the reset is audited, and every failure exits 1 with the cause and nothing on stdout.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use secrecy::{ExposeSecret, SecretString};
use sha1::{Digest, Sha1};
use sha2::Sha512;
use sqlx::SqlitePool;
use t1scout_core::audit::{Actor, AuditContext};
use t1scout_core::auth::{
    Origin, PermissionSet, RoleName, TokenName, create_role, create_token, find_token_by_tag,
};
use t1scout_core::db::{WriteTx, sqlite_connect_options, sqlite_pool_options};
use t1scout_core::id::IdSource;
use t1scout_core::time::EpochMillis;
use tempfile::TempDir;

use super::{RESTART_NOTE, STORED_NOT_SHOWN, reset, run};
use crate::auth::{
    CredentialMac, bootstrap_api_secret, env_input, generate_token, lookup_tag, matches, test_mac,
    test_values, token_tags,
};
use crate::config::{Config, DATABASE_FILE_NAME, ENV_PEPPER};
use crate::keys::KeyInput;
use crate::store::Store;

const T: i64 = 1_768_464_000_000;

fn now() -> EpochMillis {
    EpochMillis::new(T)
}

/// The same generated key text `test_mac(seed)` uses.
fn key_hex(seed: u8) -> Option<KeyInput> {
    let text: String = (0..32_u8)
        .map(|i| format!("{:02x}", seed.wrapping_mul(31).wrapping_add(i)))
        .collect();
    Some(KeyInput::Text(SecretString::from(text)))
}

/// A migrated database in `dir`, closed again.
async fn migrated(dir: &TempDir) -> PathBuf {
    let path = dir.path().join(DATABASE_FILE_NAME);
    Store::open(&path).await.expect("store").close().await;
    path
}

/// A migrated database with the generated 32-character secret stored at a first start.
async fn with_old_secret(dir: &TempDir) -> (PathBuf, Store) {
    let path = migrated(dir).await;
    let store = Store::open_existing(&path).await.expect("open existing");
    bootstrap_api_secret(
        &store,
        &test_mac(1),
        Some(env_input(test_values::S32).await),
        now(),
    )
    .await
    .expect("bootstrap");
    (path, store)
}

/// `admin reset-secret` with the keys of `test_mac(1)`, no API-secret variables, and `path` as the database.
fn config(path: &Path) -> Config {
    let path = path.to_str().expect("utf-8 path");
    let mut config = Config::parse_without_env(&["--database-path", path, "admin", "reset-secret"])
        .expect("config");
    config.pepper = key_hex(1);
    config.encryption_key = key_hex(101);
    config.jwt_key = key_hex(201);
    config
}

struct Output {
    code: ExitCode,
    stdout: String,
    stderr: String,
}

async fn run_command(config: Config) -> Output {
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let code = run(config, &mut stdout, &mut stderr).await;
    Output {
        code,
        stdout: String::from_utf8(stdout).expect("utf-8"),
        stderr: String::from_utf8(stderr).expect("utf-8"),
    }
}

async fn reset_on(store: &Store, mac: &CredentialMac) -> Output {
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let code = reset(store, mac, now(), &mut stdout, &mut stderr).await;
    Output {
        code,
        stdout: String::from_utf8(stdout).expect("utf-8"),
        stderr: String::from_utf8(stderr).expect("utf-8"),
    }
}

/// The printed secret, without its line break.
fn printed(output: &Output) -> SecretString {
    let line = output.stdout.strip_suffix('\n').expect("one line");
    assert!(
        !line.contains('\n'),
        "exactly one line: {:?}",
        output.stdout
    );
    SecretString::from(line)
}

fn lower_hex(digest: &[u8]) -> SecretString {
    let mut hex = vec![0_u8; 2 * digest.len()];
    SecretString::from(base16ct::lower::encode_str(digest, &mut hex).expect("hex"))
}

fn sha1_hex(secret: &str) -> SecretString {
    lower_hex(&Sha1::digest(secret.as_bytes()))
}

fn sha512_hex(secret: &str) -> SecretString {
    lower_hex(&Sha512::digest(secret.as_bytes()))
}

/// Accepted by a freshly started server (a new bootstrap without input, as at every later start).
async fn accepted_after_restart(
    store: &Store,
    mac: &CredentialMac,
    presented: &SecretString,
) -> bool {
    let state = bootstrap_api_secret(store, mac, None, now())
        .await
        .expect("bootstrap");
    let tags = state.into_tags().expect("a secret is stored");
    matches(mac, &tags, presented)
}

async fn audit_rows(pool: &SqlitePool) -> Vec<(String, String)> {
    sqlx::query_as("SELECT action, actor_kind FROM audit_log WHERE action = 'reset_secret'")
        .fetch_all(pool)
        .await
        .expect("audit rows")
}

async fn secret_row(pool: &SqlitePool) -> Option<(Vec<u8>, Vec<u8>)> {
    sqlx::query_as("SELECT sha1_tag, sha512_tag FROM api_secret")
        .fetch_optional(pool)
        .await
        .expect("secret row")
}

#[tokio::test]
async fn after_a_reset_and_a_restart_only_the_new_secret_is_accepted() {
    let dir = TempDir::new().expect("temp dir");
    let (_path, store) = with_old_secret(&dir).await;
    let mac = test_mac(1);

    let output = reset_on(&store, &mac).await;
    assert_eq!(output.code, ExitCode::SUCCESS, "{}", output.stderr);
    let new = printed(&output);

    let new_sha1 = sha1_hex(new.expose_secret());
    let new_sha1_upper = SecretString::from(new_sha1.expose_secret().to_uppercase());
    for presented in [&new_sha1, &new_sha1_upper, &sha512_hex(new.expose_secret())] {
        assert!(accepted_after_restart(&store, &mac, presented).await);
    }
    for old in [
        SecretString::from(test_values::S32_SHA1),
        SecretString::from(test_values::S32_SHA512),
    ] {
        assert!(!accepted_after_restart(&store, &mac, &old).await);
    }
    store.close().await;
}

#[tokio::test]
async fn the_reset_is_in_the_audit_log_with_actor_system() {
    let dir = TempDir::new().expect("temp dir");
    let (_path, store) = with_old_secret(&dir).await;
    let output = reset_on(&store, &test_mac(1)).await;
    assert_eq!(output.code, ExitCode::SUCCESS, "{}", output.stderr);
    assert_eq!(
        audit_rows(store.pool()).await,
        [("reset_secret".to_owned(), "system".to_owned())]
    );
    store.close().await;
}

#[tokio::test]
async fn the_new_secret_is_48_lower_case_hex_and_each_reset_makes_another() {
    let dir = TempDir::new().expect("temp dir");
    let (_path, store) = with_old_secret(&dir).await;
    let first = reset_on(&store, &test_mac(1)).await;
    let second = reset_on(&store, &test_mac(1)).await;
    for output in [&first, &second] {
        let secret = printed(output);
        let text = secret.expose_secret();
        assert_eq!(text.len(), 48);
        assert!(
            text.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
            "lower-case hex"
        );
        assert!(output.stderr.contains(RESTART_NOTE), "{}", output.stderr);
    }
    assert_ne!(
        printed(&first).expose_secret(),
        printed(&second).expose_secret()
    );
    assert_eq!(audit_rows(store.pool()).await.len(), 2);
    store.close().await;
}

#[tokio::test]
async fn api_secret_variables_do_not_affect_the_command() {
    let dir = TempDir::new().expect("temp dir");
    let (path, store) = with_old_secret(&dir).await;
    let mut config = config(&path);
    config.api_secret = Some(KeyInput::Text(SecretString::from(test_values::S32)));
    config.api_secret_file = Some(dir.path().join("missing-secret-file"));

    let output = run_command(config).await;
    assert_eq!(output.code, ExitCode::SUCCESS, "{}", output.stderr);
    let new = printed(&output);
    let mac = test_mac(1);
    assert!(accepted_after_restart(&store, &mac, &sha1_hex(new.expose_secret())).await);
    assert!(
        !accepted_after_restart(&store, &mac, &SecretString::from(test_values::S32_SHA1)).await
    );
    store.close().await;
}

#[tokio::test]
async fn a_missing_pepper_exits_1_naming_the_variable_and_touches_nothing() {
    let dir = TempDir::new().expect("temp dir");
    let (path, store) = with_old_secret(&dir).await;
    let before = secret_row(store.pool()).await;
    let mut config = config(&path);
    config.pepper = None;

    let output = run_command(config).await;
    assert_eq!(output.code, ExitCode::FAILURE);
    assert!(output.stdout.is_empty());
    assert!(
        output.stderr.contains("invalid key settings"),
        "{}",
        output.stderr
    );
    assert!(output.stderr.contains(ENV_PEPPER), "{}", output.stderr);
    assert_eq!(secret_row(store.pool()).await, before);
    assert!(audit_rows(store.pool()).await.is_empty());
    store.close().await;
}

#[tokio::test]
async fn a_missing_database_exits_1_and_is_not_created() {
    let dir = TempDir::new().expect("temp dir");
    let path = dir.path().join(DATABASE_FILE_NAME);
    let output = run_command(config(&path)).await;
    assert_eq!(output.code, ExitCode::FAILURE);
    assert!(output.stdout.is_empty());
    assert!(
        output.stderr.contains("does not exist"),
        "{}",
        output.stderr
    );
    assert!(!path.exists());
}

/// Accepts nothing: a closed pipe.
struct ClosedPipe;

impl Write for ClosedPipe {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::Error::from(io::ErrorKind::BrokenPipe))
    }

    fn flush(&mut self) -> io::Result<()> {
        Err(io::Error::from(io::ErrorKind::BrokenPipe))
    }
}

#[tokio::test]
async fn a_failed_print_exits_1_and_says_the_secret_was_stored() {
    let dir = TempDir::new().expect("temp dir");
    let (_path, store) = with_old_secret(&dir).await;
    let mut stderr = Vec::new();
    let code = reset(&store, &test_mac(1), now(), &mut ClosedPipe, &mut stderr).await;
    let stderr = String::from_utf8(stderr).expect("utf-8");
    assert_eq!(code, ExitCode::FAILURE);
    assert!(stderr.contains(STORED_NOT_SHOWN), "{stderr}");
    assert!(!stderr.contains(RESTART_NOTE), "{stderr}");
    assert_eq!(audit_rows(store.pool()).await.len(), 1);
    store.close().await;
}

#[tokio::test]
async fn a_locked_database_exits_1_and_keeps_the_old_secret() {
    let dir = TempDir::new().expect("temp dir");
    let (path, seeded) = with_old_secret(&dir).await;
    let before = secret_row(seeded.pool()).await;
    seeded.close().await;

    // Another writer holds the lock; this store gives up after 100 ms instead of the production 5 s.
    let holder = SqlitePool::connect_with(sqlite_connect_options(&path))
        .await
        .expect("holder");
    let lock = holder.begin_with("BEGIN IMMEDIATE").await.expect("lock");
    let store = Store::open_existing_with(
        &path,
        sqlite_pool_options().after_connect(|conn, _| {
            Box::pin(async move {
                sqlx::query("PRAGMA busy_timeout = 100")
                    .execute(conn)
                    .await
                    .map(|_| ())
            })
        }),
    )
    .await
    .expect("open existing while locked");

    let output = reset_on(&store, &test_mac(1)).await;
    lock.rollback().await.expect("release");
    holder.close().await;

    assert_eq!(output.code, ExitCode::FAILURE);
    assert!(output.stdout.is_empty(), "nothing printed");
    assert!(
        output.stderr.contains("cannot reset the API secret"),
        "{}",
        output.stderr
    );
    assert!(
        output.stderr.contains("database is locked"),
        "{}",
        output.stderr
    );
    assert_eq!(secret_row(store.pool()).await, before);
    assert!(audit_rows(store.pool()).await.is_empty());
    store.close().await;
}

async fn begin(store: &Store) -> WriteTx {
    WriteTx::begin(
        store.pool(),
        store.change_feed(),
        AuditContext {
            actor: Actor::System,
            client_ip: None,
        },
        now(),
    )
    .await
    .expect("begin")
}

#[tokio::test]
async fn access_tokens_keep_working_after_a_reset() {
    let dir = TempDir::new().expect("temp dir");
    let (_path, store) = with_old_secret(&dir).await;
    let mac = test_mac(1);
    let ids = IdSource::sequence(T as u64, 1);
    let role = RoleName::new("read".to_owned()).expect("role");
    let name = TokenName::new("phone".to_owned()).expect("name");
    let token = generate_token(&name).expect("token");
    // One audited change per transaction.
    let mut tx = begin(&store).await;
    create_role(
        &mut tx,
        &ids,
        role.clone(),
        Origin::T1scout,
        None,
        None,
        PermissionSet::empty(),
    )
    .await
    .expect("role");
    tx.commit().await.expect("commit role");
    let mut tx = begin(&store).await;
    let created = create_token(
        &mut tx,
        &ids,
        name,
        None,
        &token_tags(&mac, &token),
        &[role],
    )
    .await
    .expect("create token");
    tx.commit().await.expect("commit");
    let secrets_before: Vec<(Vec<u8>, Vec<u8>, Vec<u8>)> =
        sqlx::query_as("SELECT token_id, secret_tag, sha1_tag FROM token_secrets")
            .fetch_all(store.pool())
            .await
            .expect("token secrets");

    let output = reset_on(&store, &mac).await;
    assert_eq!(output.code, ExitCode::SUCCESS, "{}", output.stderr);

    let secrets_after: Vec<(Vec<u8>, Vec<u8>, Vec<u8>)> =
        sqlx::query_as("SELECT token_id, secret_tag, sha1_tag FROM token_secrets")
            .fetch_all(store.pool())
            .await
            .expect("token secrets");
    assert_eq!(secrets_after, secrets_before);
    let (form, tag) = lookup_tag(&mac, &token).expect("a token shape");
    let mut conn = store.pool().acquire().await.expect("acquire");
    let grant = find_token_by_tag(&mut conn, form, &tag)
        .await
        .expect("lookup")
        .expect("the token still resolves");
    assert_eq!(grant.id, created.id);
    drop(conn);
    store.close().await;
}
