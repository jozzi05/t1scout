//! API secret: input reading, bootstrap against a temporary database, and matching. Numbers follow the plan's
//! required test list.

use std::error::Error as _;
use std::path::{Path, PathBuf};

use tempfile::TempDir;

use super::test_values::{S32, S32_SHA1, S32_SHA512};
use super::*;
use crate::auth::CredentialResolver;
use crate::auth::tests::env_input;
use crate::config::DATABASE_FILE_NAME;
use t1scout_core::test_db::capture_logs_with;
use tracing_subscriber::EnvFilter;

const T: i64 = 1_768_464_000_000;
/// 31 characters: one short of [`MIN_SECRET_CHARS`].
const S31: &str = "generated-test-secret-012345678";
const OTHER: &str = "generated-other-secret-987654321";
/// Non-ASCII known answer, 32 characters.
const NON_ASCII: &str = "zażółć-gęślą-jaźń-generated-0001";
const NON_ASCII_SHA1: &str = "48e45ae686fb4ccd189a2ec6d2f722b0541f6ad9";
const NON_ASCII_SHA512: &str = "be3600e286894e086113db51706e87590c7c8327241f67701939fce36d572a64\
                                33bccc0e8c076942c03ec5bd3254fc321b72a48cdb6b0ffe1849865155acc3ec";

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn secret(value: &str) -> SecretString {
    SecretString::from(value)
}

fn tags_of(mac: &CredentialMac, value: &str) -> ApiSecretTags {
    let d = digests(&secret(value));
    ApiSecretTags {
        sha1: mac.tag(LABEL_SHA1, d.sha1.expose_secret()),
        sha512: mac.tag(LABEL_SHA512, d.sha512.expose_secret()),
    }
}

fn sha1_hex(value: &str) -> String {
    hex(digests(&secret(value)).sha1.expose_secret())
}

fn sha512_hex(value: &str) -> String {
    hex(digests(&secret(value)).sha512.expose_secret())
}

/// Alternating case: `aE5aD0…`.
fn mixed_case(hex: &str) -> String {
    hex.chars()
        .enumerate()
        .map(|(i, c)| {
            if i % 2 == 0 {
                c
            } else {
                c.to_ascii_uppercase()
            }
        })
        .collect()
}

fn matches_str(mac: &CredentialMac, stored: &ApiSecretTags, presented: &str) -> bool {
    matches(mac, stored, &secret(presented))
}

/// Every form of `value` that must never be logged or stored: the value, its hex digests in both cases, and
/// the hex of `tags`.
fn needles(value: &str, tags: Option<&ApiSecretTags>) -> Vec<String> {
    let mut out = vec![
        value.to_owned(),
        sha1_hex(value),
        sha1_hex(value).to_uppercase(),
        sha512_hex(value),
        sha512_hex(value).to_uppercase(),
    ];
    if let Some(tags) = tags {
        for tag in [&tags.sha1, &tags.sha512] {
            out.push(hex(tag));
            out.push(hex(tag).to_uppercase());
            out.push(format!("{tag:?}"));
        }
    }
    out
}

fn assert_clean(text: &str, value: &str, tags: Option<&ApiSecretTags>) {
    for needle in needles(value, tags) {
        assert!(!text.contains(&needle), "leaked {needle:?} in {text}");
    }
}

/// A log line at `level` containing `needle`.
fn logged(text: &str, level: &str, needle: &str) -> bool {
    text.lines()
        .any(|line| line.contains(&format!(" {level} ")) && line.contains(needle))
}

fn rendered(err: &ApiSecretError) -> String {
    let mut out = format!("{err} {err:?}");
    let mut source = err.source();
    while let Some(inner) = source {
        out.push_str(&format!(" {inner} {inner:?}"));
        source = inner.source();
    }
    out
}

struct Db {
    dir: TempDir,
    store: Store,
    path: PathBuf,
}

async fn open_db() -> Db {
    let dir = TempDir::new().expect("temp dir");
    let path = dir.path().join(DATABASE_FILE_NAME);
    let store = Store::open(&path).await.expect("store");
    Db { dir, store, path }
}

async fn row(store: &Store) -> Option<(Vec<u8>, Vec<u8>, i64)> {
    sqlx::query_as("SELECT sha1_tag, sha512_tag, created_at FROM api_secret")
        .fetch_optional(store.pool())
        .await
        .expect("row")
}

async fn secret_count(store: &Store) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM api_secret")
        .fetch_one(store.pool())
        .await
        .expect("secret count")
}

async fn audit_count(store: &Store) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM audit_log")
        .fetch_one(store.pool())
        .await
        .expect("audit count")
}

/// Every audit_log column as text/hex, so a scan can look for secret forms.
async fn audit_row_text(store: &Store) -> String {
    use sqlx::Row;
    let row = sqlx::query(
        "SELECT CAST(id AS TEXT) AS id, CAST(at AS TEXT) AS at, actor_kind, hex(actor_id) AS actor_id,
                client_ip, action, subject, hex(document_ids) AS document_ids, CAST(count AS TEXT) AS count,
                target
         FROM audit_log",
    )
    .fetch_one(store.pool())
    .await
    .expect("audit row");
    [
        "id",
        "at",
        "actor_kind",
        "actor_id",
        "client_ip",
        "action",
        "subject",
        "document_ids",
        "count",
        "target",
    ]
    .into_iter()
    .map(|col| row.get::<Option<String>, _>(col).unwrap_or_default())
    .collect::<Vec<_>>()
    .join(" ")
}

fn assert_audit_row_has_no_secret(text: &str, value: &str, tags: &ApiSecretTags) {
    assert_clean(text, value, Some(tags));
    for needle in [ENV_API_SECRET, ENV_API_SECRET_FILE, "T1SCOUT_PEPPER"] {
        assert!(!text.contains(needle), "leaked {needle:?} in {text}");
    }
}

fn write_file(dir: &Path, name: &str, contents: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, contents).expect("write");
    path
}

async fn file_input(path: PathBuf) -> Result<Option<ApiSecretInput>, ApiSecretError> {
    ApiSecretInput::read(ApiSecretSources {
        value: None,
        file: Some(path),
    })
    .await
}

async fn bootstrap(
    db: &Db,
    mac: &CredentialMac,
    input: Option<ApiSecretInput>,
    at: i64,
) -> Result<ApiSecretState, ApiSecretError> {
    bootstrap_api_secret(&db.store, mac, input, EpochMillis::new(at)).await
}

fn tags(state: &ApiSecretState) -> &ApiSecretTags {
    state.0.as_ref().expect("a stored secret")
}

// --- Matching (1–10) ---

#[test]
fn digests_are_nightscout_gen_hash_known_answers() {
    assert_eq!(sha1_hex(S32), S32_SHA1);
    assert_eq!(sha512_hex(S32), S32_SHA512);
    assert_eq!(sha1_hex(NON_ASCII), NON_ASCII_SHA1);
    assert_eq!(sha512_hex(NON_ASCII), NON_ASCII_SHA512);
    assert_eq!(NON_ASCII.chars().count(), MIN_SECRET_CHARS);
}

#[test]
fn t01_sha1_lower_hex_matches() {
    let mac = test_mac(1);
    assert!(matches_str(&mac, &tags_of(&mac, S32), S32_SHA1));
    assert!(matches_str(&mac, &tags_of(&mac, NON_ASCII), NON_ASCII_SHA1));
}

#[test]
fn t02_sha1_upper_and_mixed_hex_match() {
    let mac = test_mac(1);
    let stored = tags_of(&mac, S32);
    assert!(matches_str(&mac, &stored, &S32_SHA1.to_uppercase()));
    let mixed = mixed_case(S32_SHA1);
    assert_ne!(mixed, S32_SHA1);
    assert!(matches_str(&mac, &stored, &mixed));
}

#[test]
fn t03_sha512_lower_matches_upper_and_mixed_do_not() {
    let mac = test_mac(1);
    let stored = tags_of(&mac, S32);
    assert!(matches_str(&mac, &stored, S32_SHA512));
    assert!(!matches_str(&mac, &stored, &S32_SHA512.to_uppercase()));
    assert!(!matches_str(&mac, &stored, &mixed_case(S32_SHA512)));
}

#[test]
fn t04_plain_secret_does_not_match() {
    let mac = test_mac(1);
    assert!(!matches_str(&mac, &tags_of(&mac, S32), S32));
    // A plain secret that happens to be 40 hex characters is still only tried as a SHA-1 digest.
    // Generated at runtime: the hex digits in order, repeated, cut to 40.
    let hex_secret = &"0123456789abcdef".repeat(3)[..SHA1_HEX_LEN];
    assert!(!matches_str(&mac, &tags_of(&mac, hex_secret), hex_secret));
}

#[test]
fn t05_digests_of_another_secret_do_not_match() {
    let mac = test_mac(1);
    let stored = tags_of(&mac, S32);
    assert!(!matches_str(&mac, &stored, &sha1_hex(OTHER)));
    assert!(!matches_str(&mac, &stored, &sha512_hex(OTHER)));
    // The SHA-1 hex where the SHA-512 is expected, padded to 128: no match.
    assert!(!matches_str(&mac, &stored, &S32_SHA1.repeat(4)[..128]));
}

#[test]
fn t06_other_lengths_and_non_hex_never_match_or_panic() {
    let mac = test_mac(1);
    let stored = tags_of(&mac, S32);
    for len in [0, 1, 39, 41, 64, 127, 129, 4096] {
        let value = "a".repeat(len);
        assert!(!matches_str(&mac, &stored, &value), "length {len}");
    }
    assert!(!matches_str(&mac, &stored, &S32_SHA1[..39]));
    assert!(!matches_str(&mac, &stored, &format!("{S32_SHA1}0")));
    assert!(!matches_str(&mac, &stored, &S32_SHA512[..127]));
    assert!(!matches_str(&mac, &stored, &format!("{S32_SHA512}0")));
    let non_hex_sha1 = format!("g{}", &S32_SHA1[1..]);
    let non_hex_sha512 = format!("g{}", &S32_SHA512[1..]);
    assert!(!matches_str(&mac, &stored, &non_hex_sha1));
    assert!(!matches_str(&mac, &stored, &non_hex_sha512));
    assert!(!matches_str(&mac, &stored, &"ż".repeat(20)));
    assert!(!matches_str(&mac, &stored, &"ż".repeat(64)));
}

#[tokio::test]
async fn t07_no_stored_secret_matches_nothing() {
    let resolver = CredentialResolver::new(test_mac(1), ApiSecretState::none());
    for value in [S32, S32_SHA1, S32_SHA512] {
        assert_eq!(resolver.check_api_secret(&secret(value)).await, Ok(false));
    }
}

#[test]
fn t08_tags_from_another_pepper_do_not_match() {
    let (a, b) = (test_mac(1), test_mac(2));
    let under_a = tags_of(&a, S32);
    assert_ne!(under_a, tags_of(&b, S32));
    assert!(matches_str(&a, &under_a, S32_SHA1));
    assert!(!matches_str(&b, &under_a, S32_SHA1));
    assert!(!matches_str(&b, &under_a, S32_SHA512));
}

#[test]
fn t09_sha1_and_sha512_labels_are_separate() {
    let mac = test_mac(1);
    let data = [0x5a_u8; SHA1_LEN];
    let tag = mac.tag(LABEL_SHA1, &data);
    assert_ne!(tag, mac.tag(LABEL_SHA512, &data));
    assert!(mac.verify(LABEL_SHA1, &data, &tag));
    assert!(!mac.verify(LABEL_SHA512, &data, &tag));
    // Stored tags with the fields swapped match neither digest.
    let stored = tags_of(&mac, S32);
    let swapped = ApiSecretTags {
        sha1: stored.sha512,
        sha512: stored.sha1,
    };
    assert!(!matches_str(&mac, &swapped, S32_SHA1));
    assert!(!matches_str(&mac, &swapped, S32_SHA512));
}

#[tokio::test]
async fn t10_debug_output_shows_no_secret_digest_or_tag() {
    let db = open_db().await;
    let mac = test_mac(1);
    let state = bootstrap(&db, &mac, Some(env_input(S32).await), T)
        .await
        .expect("bootstrap");
    let stored = tags(&state).clone();
    let sources = ApiSecretSources {
        value: Some(KeyInput::Text(secret(S32))),
        file: Some(PathBuf::from("/run/secrets/api_secret")),
    };
    let input = env_input(S32).await;
    let outputs = [
        format!("{state:?}"),
        format!("{input:?}"),
        format!("{sources:?}"),
        format!("{stored:?}"),
        format!("{mac:?}"),
    ];
    for out in &outputs {
        assert_clean(out, S32, Some(&stored));
    }
    assert_eq!(outputs[0], "ApiSecretState { set: true }");
    assert_eq!(outputs[1], "ApiSecretInput { source: Env, .. }");
    assert_eq!(outputs[3], "ApiSecretTags { .. }");
    assert_eq!(outputs[4], r#"CredentialMac("[REDACTED]")"#);
}

// --- Input reading (11–15b) ---

#[tokio::test]
async fn t11_env_is_used_and_file_is_trimmed() {
    let input = env_input(S32).await;
    assert_eq!(input.source, InputSource::Env);
    assert_eq!(input.secret.expose_secret(), S32);

    let dir = TempDir::new().expect("temp dir");
    for (name, contents) in [
        ("lf", format!("{S32}\n")),
        ("crlf", format!("{S32}\r\n")),
        ("bom", format!("\u{FEFF}{S32}\n")),
        ("spaces", format!("  \t{S32} \n\n")),
    ] {
        let path = write_file(dir.path(), name, contents.as_bytes());
        let input = file_input(path).await.expect("read").expect("set");
        assert_eq!(input.source, InputSource::File, "{name}");
        assert_eq!(input.secret.expose_secret(), S32, "{name}");
    }
}

#[tokio::test]
async fn t12_both_set_is_refused_without_the_value() {
    let dir = TempDir::new().expect("temp dir");
    let path = write_file(dir.path(), "secret", S32.as_bytes());
    let err = ApiSecretInput::read(ApiSecretSources {
        value: Some(KeyInput::Text(secret(OTHER))),
        file: Some(path),
    })
    .await
    .expect_err("both set");
    assert!(matches!(err, ApiSecretError::BothSet), "{err:?}");
    assert_eq!(
        err.to_string(),
        "set API_SECRET or API_SECRET_FILE, not both"
    );
    assert_clean(&rendered(&err), S32, None);
    assert_clean(&rendered(&err), OTHER, None);
}

#[tokio::test]
async fn t13_empty_values_count_as_missing() {
    let empty = Some(KeyInput::Text(secret("")));
    let read = ApiSecretInput::read(ApiSecretSources {
        value: empty.clone(),
        file: None,
    })
    .await
    .expect("read");
    assert!(read.is_none());

    let dir = TempDir::new().expect("temp dir");
    let path = write_file(dir.path(), "secret", S32.as_bytes());
    let input = ApiSecretInput::read(ApiSecretSources {
        value: empty,
        file: Some(path),
    })
    .await
    .expect("read")
    .expect("file used");
    assert_eq!(input.source, InputSource::File);
    assert_eq!(input.secret.expose_secret(), S32);

    let blank = write_file(dir.path(), "blank", "  \r\n\t\u{FEFF}\n".as_bytes());
    assert!(file_input(blank).await.expect("read").is_none());
}

#[tokio::test]
async fn t14_unreadable_and_non_utf8_files_name_the_path_only() {
    let dir = TempDir::new().expect("temp dir");
    let missing = dir.path().join("missing");
    let err = file_input(missing.clone()).await.expect_err("missing");
    match &err {
        ApiSecretError::ReadFile { path, source } => {
            assert_eq!(path, &missing);
            assert_eq!(source.kind(), std::io::ErrorKind::NotFound);
        }
        other => panic!("expected ReadFile, got {other:?}"),
    }
    assert!(err.to_string().contains(ENV_API_SECRET_FILE), "{err}");
    assert!(
        err.to_string().contains(&missing.display().to_string()),
        "{err}"
    );

    let mut bytes = b"MARKER-generated-secret-".to_vec();
    bytes.extend_from_slice(&[0xff, 0xfe, 0xfd]);
    let path = write_file(dir.path(), "latin", &bytes);
    let err = file_input(path.clone()).await.expect_err("not utf-8");
    assert!(
        matches!(&err, ApiSecretError::FileNotUtf8 { path: p } if p == &path),
        "{err:?}"
    );
    let out = rendered(&err);
    assert!(out.contains(&path.display().to_string()), "{out}");
    assert!(!out.contains("MARKER"), "file bytes leaked: {out}");
}

#[tokio::test]
async fn t15_non_utf8_env_is_named() {
    let err = ApiSecretInput::read(ApiSecretSources {
        value: Some(KeyInput::NotUtf8),
        file: None,
    })
    .await
    .expect_err("not utf-8");
    assert!(matches!(err, ApiSecretError::NotUtf8), "{err:?}");
    assert_eq!(err.to_string(), "API_SECRET is not valid UTF-8");
}

#[tokio::test]
async fn t15b_env_is_used_untrimmed() {
    let padded = format!("{S32} ");
    let input = env_input(&padded).await;
    assert_eq!(input.secret.expose_secret(), padded);
    assert_ne!(sha1_hex(&padded), S32_SHA1);
    assert_ne!(sha512_hex(&padded), S32_SHA512);

    let space = env_input(" ").await;
    assert_eq!(space.secret.expose_secret(), " ");
}

// --- Bootstrap (16–24) ---

#[tokio::test]
async fn t16_first_start_stores_the_tags_and_names_the_variable() {
    let db = open_db().await;
    let mac = test_mac(1);
    let (buf, guard) = capture_logs_with(EnvFilter::new("trace"));
    let state = bootstrap(&db, &mac, Some(env_input(S32).await), T)
        .await
        .expect("bootstrap");
    drop(guard);
    let expected = tags_of(&mac, S32);
    assert_eq!(tags(&state), &expected);
    let (sha1, sha512, created_at) = row(&db.store).await.expect("row");
    assert_eq!(sha1, expected.sha1);
    assert_eq!(sha512, expected.sha512);
    assert_eq!(created_at, T);
    let text = buf.text();
    assert!(
        logged(&text, "INFO", "API secret stored from API_SECRET"),
        "{text}"
    );
    assert_clean(&text, S32, Some(&expected));

    // File form names API_SECRET_FILE.
    let db = open_db().await;
    let path = write_file(db.dir.path(), "secret", format!("{S32}\n").as_bytes());
    let (buf, guard) = capture_logs_with(EnvFilter::new("trace"));
    bootstrap(&db, &mac, file_input(path).await.expect("read"), T)
        .await
        .expect("bootstrap");
    drop(guard);
    let text = buf.text();
    assert!(
        logged(&text, "INFO", "API secret stored from API_SECRET_FILE"),
        "{text}"
    );
    assert_clean(&text, S32, Some(&expected));
}

#[tokio::test]
async fn t17_same_value_writes_nothing_and_env_warns() {
    let db = open_db().await;
    let mac = test_mac(1);
    bootstrap(&db, &mac, Some(env_input(S32).await), T)
        .await
        .expect("first");
    let before = row(&db.store).await.expect("row");

    let (buf, guard) = capture_logs_with(EnvFilter::new("trace"));
    let state = bootstrap(&db, &mac, Some(env_input(S32).await), T + 60_000)
        .await
        .expect("restart");
    drop(guard);
    assert_eq!(row(&db.store).await.expect("row"), before);
    assert_eq!(before.2, T);
    assert!(matches(&mac, tags(&state), &secret(S32_SHA1)));
    let text = buf.text();
    assert!(
        logged(
            &text,
            "WARN",
            "API_SECRET is still set; the stored secret is used"
        ),
        "{text}"
    );
    assert!(!text.contains("differs"), "{text}");
    assert_clean(&text, S32, Some(tags(&state)));

    // File form: same value is a debug line, no warning.
    let path = write_file(db.dir.path(), "secret", S32.as_bytes());
    let (buf, guard) = capture_logs_with(EnvFilter::new("trace"));
    bootstrap(
        &db,
        &mac,
        file_input(path).await.expect("read"),
        T + 120_000,
    )
    .await
    .expect("restart with file");
    drop(guard);
    assert_eq!(row(&db.store).await.expect("row"), before);
    let text = buf.text();
    assert!(!text.contains(" WARN "), "{text}");
    assert!(
        logged(
            &text,
            "DEBUG",
            "API_SECRET_FILE matches the stored API secret"
        ),
        "{text}"
    );
}

#[tokio::test]
async fn t18_different_value_is_ignored_with_the_recovery_pointer() {
    let db = open_db().await;
    let mac = test_mac(1);
    bootstrap(&db, &mac, Some(env_input(S32).await), T)
        .await
        .expect("first");
    let before = row(&db.store).await.expect("row");

    let (buf, guard) = capture_logs_with(EnvFilter::new("trace"));
    let state = bootstrap(&db, &mac, Some(env_input(OTHER).await), T + 60_000)
        .await
        .expect("restart");
    drop(guard);
    assert_eq!(row(&db.store).await.expect("row"), before);
    assert!(matches(&mac, tags(&state), &secret(S32_SHA1)));
    assert!(!matches(&mac, tags(&state), &secret(&sha1_hex(OTHER))));
    let text = buf.text();
    assert!(
        logged(
            &text,
            "WARN",
            "API_SECRET differs from the stored API secret and is ignored"
        ),
        "{text}"
    );
    assert!(logged(&text, "WARN", RECOVERY_DOCS), "{text}");
    assert_clean(&text, S32, Some(tags(&state)));
    assert_clean(&text, OTHER, None);

    // File form names API_SECRET_FILE.
    let path = write_file(db.dir.path(), "secret", OTHER.as_bytes());
    let (buf, guard) = capture_logs_with(EnvFilter::new("trace"));
    bootstrap(
        &db,
        &mac,
        file_input(path).await.expect("read"),
        T + 120_000,
    )
    .await
    .expect("restart with file");
    drop(guard);
    assert_eq!(row(&db.store).await.expect("row"), before);
    let text = buf.text();
    assert!(
        logged(
            &text,
            "WARN",
            "API_SECRET_FILE differs from the stored API secret and is ignored"
        ),
        "{text}"
    );
    assert!(logged(&text, "WARN", RECOVERY_DOCS), "{text}");
    assert_clean(&text, OTHER, None);
}

#[tokio::test]
async fn t18b_changed_pepper_reports_the_same_value_as_different() {
    let db = open_db().await;
    bootstrap(&db, &test_mac(1), Some(env_input(S32).await), T)
        .await
        .expect("pepper A");
    let before = row(&db.store).await.expect("row");

    let pepper_b = test_mac(2);
    let (buf, guard) = capture_logs_with(EnvFilter::new("trace"));
    let state = bootstrap(&db, &pepper_b, Some(env_input(S32).await), T + 60_000)
        .await
        .expect("pepper B");
    drop(guard);
    assert_eq!(row(&db.store).await.expect("row"), before);
    assert!(!matches(&pepper_b, tags(&state), &secret(S32_SHA1)));
    let text = buf.text();
    assert!(
        logged(
            &text,
            "WARN",
            "API_SECRET differs from the stored API secret"
        ),
        "{text}"
    );
    assert!(logged(&text, "WARN", RECOVERY_DOCS), "{text}");
    assert_clean(&text, S32, Some(tags(&state)));
}

#[tokio::test]
async fn t19_without_input_the_stored_secret_still_matches_and_is_logged() {
    let db = open_db().await;
    let mac = test_mac(1);
    bootstrap(&db, &mac, Some(env_input(S32).await), T)
        .await
        .expect("first");
    let (buf, guard) = capture_logs_with(EnvFilter::new("trace"));
    let state = bootstrap(&db, &mac, None, T + 60_000)
        .await
        .expect("restart");
    drop(guard);
    let resolver = CredentialResolver::new(mac, state);
    assert_eq!(resolver.check_api_secret(&secret(S32_SHA1)).await, Ok(true));
    assert_eq!(
        resolver.check_api_secret(&secret(S32_SHA512)).await,
        Ok(true)
    );
    let text = buf.text();
    assert!(!text.contains("no API secret is set"), "{text}");
    assert!(
        logged(&text, "INFO", "using the stored API secret"),
        "{text}"
    );
    assert_clean(&text, S32, None);
}

#[tokio::test]
async fn t20_new_secret_needs_32_characters() {
    assert_eq!(S31.chars().count(), MIN_SECRET_CHARS - 1);
    let db = open_db().await;
    let mac = test_mac(1);
    let (buf, guard) = capture_logs_with(EnvFilter::new("trace"));
    let err = bootstrap(&db, &mac, Some(env_input(S31).await), T)
        .await
        .expect_err("too short");
    drop(guard);
    assert!(
        matches!(
            err,
            ApiSecretError::TooShort {
                var: ENV_API_SECRET
            }
        ),
        "{err:?}"
    );
    assert_eq!(
        err.to_string(),
        "API_SECRET must be at least 32 characters for a new API secret"
    );
    assert_eq!(row(&db.store).await, None);
    assert_clean(&rendered(&err), S31, None);
    assert_clean(&buf.text(), S31, None);

    let (buf, guard) = capture_logs_with(EnvFilter::new("trace"));
    bootstrap(&db, &mac, Some(env_input(S32).await), T)
        .await
        .expect("32 characters");
    drop(guard);
    let before = row(&db.store).await.expect("stored");
    assert_clean(&buf.text(), S32, Some(&tags_of(&mac, S32)));

    let (buf, guard) = capture_logs_with(EnvFilter::new("trace"));
    bootstrap(&db, &mac, Some(env_input(S31).await), T + 60_000)
        .await
        .expect("short value with a stored secret");
    drop(guard);
    assert_eq!(row(&db.store).await.expect("row"), before);
    let text = buf.text();
    assert!(logged(&text, "WARN", "API_SECRET differs"), "{text}");
    assert_clean(&text, S31, None);
}

#[tokio::test]
async fn bootstrap_stores_secret_and_one_audit_row() {
    let db = open_db().await;
    let mac = test_mac(1);
    bootstrap(&db, &mac, Some(env_input(S32).await), T)
        .await
        .expect("bootstrap");
    assert_eq!(secret_count(&db.store).await, 1);
    assert_eq!(audit_count(&db.store).await, 1);
    let created_at = row(&db.store).await.expect("row").2;
    let audit_at: i64 = sqlx::query_scalar("SELECT at FROM audit_log")
        .fetch_one(db.store.pool())
        .await
        .expect("audit at");
    assert_eq!(created_at, T);
    assert_eq!(audit_at, T);
    let stored = tags_of(&mac, S32);
    assert_audit_row_has_no_secret(&audit_row_text(&db.store).await, S32, &stored);
}

#[tokio::test]
async fn bootstrap_existing_row_writes_no_audit_row() {
    let db = open_db().await;
    let mac = test_mac(1);
    bootstrap(&db, &mac, Some(env_input(S32).await), T)
        .await
        .expect("first");
    assert_eq!(audit_count(&db.store).await, 1);
    bootstrap(&db, &mac, Some(env_input(S32).await), T + 60_000)
        .await
        .expect("same");
    assert_eq!(audit_count(&db.store).await, 1);
    bootstrap(&db, &mac, Some(env_input(OTHER).await), T + 120_000)
        .await
        .expect("different");
    assert_eq!(audit_count(&db.store).await, 1);
}

#[tokio::test]
async fn bootstrap_too_short_writes_nothing() {
    let db = open_db().await;
    let mac = test_mac(1);
    bootstrap(&db, &mac, Some(env_input(S31).await), T)
        .await
        .expect_err("too short");
    assert_eq!(secret_count(&db.store).await, 0);
    assert_eq!(audit_count(&db.store).await, 0);
}

#[tokio::test]
async fn bootstrap_without_input_writes_no_audit_row() {
    let db = open_db().await;
    let mac = test_mac(1);
    bootstrap(&db, &mac, None, T).await.expect("bootstrap");
    assert_eq!(secret_count(&db.store).await, 0);
    assert_eq!(audit_count(&db.store).await, 0);
}

#[tokio::test]
async fn t21_no_secret_anywhere() {
    let db = open_db().await;
    let mac = test_mac(1);
    let (buf, guard) = capture_logs_with(EnvFilter::new("trace"));
    let state = bootstrap(&db, &mac, None, T).await.expect("bootstrap");
    drop(guard);
    assert!(!state.is_set());
    assert_eq!(row(&db.store).await, None);
    let text = buf.text();
    assert!(logged(&text, "INFO", "no API secret is set"), "{text}");
    assert!(!text.contains("using the stored API secret"), "{text}");
    let resolver = CredentialResolver::new(mac, state);
    assert_eq!(
        resolver.check_api_secret(&secret(S32_SHA1)).await,
        Ok(false)
    );
}

#[tokio::test]
async fn t23_database_files_hold_no_secret_or_digest() {
    let db = open_db().await;
    let mac = test_mac(1);
    bootstrap(&db, &mac, Some(env_input(S32).await), T)
        .await
        .expect("first");
    bootstrap(&db, &mac, Some(env_input(S32).await), T + 1)
        .await
        .expect("same");
    bootstrap(&db, &mac, Some(env_input(OTHER).await), T + 2)
        .await
        .expect("different");

    let wal = PathBuf::from(format!("{}-wal", db.path.display()));
    let wal_before = std::fs::read(&wal).unwrap_or_default();
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(db.store.pool())
        .await
        .expect("checkpoint");
    let files = [
        wal_before,
        std::fs::read(&db.path).expect("database file"),
        std::fs::read(&wal).unwrap_or_default(),
    ];
    let mut forbidden: Vec<Vec<u8>> = Vec::new();
    for value in [S32, OTHER] {
        forbidden.extend(needles(value, None).into_iter().map(String::into_bytes));
        let d = digests(&secret(value));
        forbidden.push(d.sha1.expose_secret().to_vec());
        forbidden.push(d.sha512.expose_secret().to_vec());
    }
    for bytes in &files {
        for needle in &forbidden {
            assert!(
                !bytes.windows(needle.len()).any(|w| w == needle.as_slice()),
                "database bytes contain a secret form"
            );
        }
    }
    // The tag itself is in the file: the scan looks at the right bytes.
    let stored = tags_of(&mac, S32);
    assert!(files[1].windows(TAG_LEN).any(|w| w == stored.sha1));
}

// --- Startup hint ---

const NO_REQUEST_HINT: &str = "an API secret is set, but no request can present it";

#[tokio::test]
async fn startup_hints_at_the_flags_when_a_secret_is_set_and_none_is_on() {
    let db = open_db().await;
    let mac = test_mac(1);
    let state = bootstrap(&db, &mac, Some(env_input(S32).await), T)
        .await
        .expect("bootstrap");
    let (buf, guard) = capture_logs_with(EnvFilter::new("trace"));
    crate::AppState::load(
        db.store.clone(),
        mac,
        state,
        std::sync::Arc::new(t1scout_core::clock::DriftWarner::new()),
        None,
        t1scout_core::time::EpochMillis::new(1_768_464_000_000),
    )
    .await
    .expect("load");
    drop(guard);
    let text = buf.text();
    assert!(logged(&text, "INFO", NO_REQUEST_HINT), "{text}");
}

#[tokio::test]
async fn startup_gives_no_hint_when_the_header_flag_is_on() {
    use t1scout_core::audit::test_audit_context;
    use t1scout_nightscout::legacy::{Flag, Group, Switch};

    let db = open_db().await;
    let mac = test_mac(1);
    let flags = crate::AppState::load(
        db.store.clone(),
        test_mac(1),
        ApiSecretState::none(),
        std::sync::Arc::new(t1scout_core::clock::DriftWarner::new()),
        None,
        t1scout_core::time::EpochMillis::new(1_768_464_000_000),
    )
    .await
    .expect("load");
    let actor = test_audit_context();
    for switch in [
        Switch::Group(Group::ApiSecret),
        Switch::Flag(Flag::ApiSecretHeader),
    ] {
        flags
            .legacy_flags()
            .set(switch, true, actor, EpochMillis::new(T))
            .await
            .expect("switch on");
    }
    let state = bootstrap(&db, &mac, Some(env_input(S32).await), T)
        .await
        .expect("bootstrap");
    let (buf, guard) = capture_logs_with(EnvFilter::new("trace"));
    crate::AppState::load(
        db.store.clone(),
        mac,
        state,
        std::sync::Arc::new(t1scout_core::clock::DriftWarner::new()),
        None,
        t1scout_core::time::EpochMillis::new(1_768_464_000_000),
    )
    .await
    .expect("load");
    drop(guard);
    let text = buf.text();
    assert!(!text.contains(NO_REQUEST_HINT), "{text}");
}
