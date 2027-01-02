//! Binary test for `t1scout admin reset-secret`: stdout carries only the new secret, logs go to stderr even at
//! trace level, and neither stream nor the database holds anything a client could present.
#![allow(
    clippy::expect_used,
    reason = "helpers outside #[test] fns; a failed expectation fails the test"
)]

use std::path::Path;
use std::process::{Command, Output};

use sha1::{Digest, Sha1};
use sha2::Sha512;
use sqlx::Connection;
use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection};
use tempfile::TempDir;

use t1scout::config::DATABASE_FILE_NAME;
use t1scout::store::Store;

mod common;
use common::sample_hex;

/// The command with trace logging, valid keys and no API-secret variables.
fn reset_secret(data_dir: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_t1scout"))
        .args(["admin", "reset-secret"])
        .env("T1SCOUT_DATA_DIR", data_dir)
        .env("T1SCOUT_PEPPER", sample_hex(1))
        .env("T1SCOUT_ENCRYPTION_KEY", sample_hex(2))
        .env("T1SCOUT_JWT_KEY", sample_hex(3))
        .env("RUST_LOG", "trace")
        .env("NO_COLOR", "1")
        .env_remove("T1SCOUT_DATABASE_PATH")
        .env_remove("API_SECRET")
        .env_remove("API_SECRET_FILE")
        .output()
        .expect("t1scout binary should run")
}

fn lower_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[tokio::test]
async fn prints_only_the_secret_on_stdout_and_leaks_it_nowhere_else() {
    let data_dir = TempDir::new().expect("temp dir should be created");
    let path = data_dir.path().join(DATABASE_FILE_NAME);
    Store::open(&path).await.expect("store").close().await;

    let output = reset_secret(data_dir.path());
    let stdout = String::from_utf8(output.stdout).expect("utf-8 stdout");
    let stderr = String::from_utf8(output.stderr).expect("utf-8 stderr");

    assert!(output.status.success(), "{stderr}");
    let secret = stdout.strip_suffix('\n').expect("one line");
    assert_eq!(secret.len(), 48);
    assert!(
        secret
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "stdout is exactly the secret line"
    );

    assert!(stderr.contains("API secret reset"), "{stderr}");
    assert!(
        stderr.contains("still accepts the old secret until it restarts"),
        "{stderr}"
    );
    let sha1 = Sha1::digest(secret.as_bytes());
    let sha512 = Sha512::digest(secret.as_bytes());
    let stderr_lower = stderr.to_lowercase();
    assert!(!stderr_lower.contains(secret), "secret on stderr");
    for hash in [lower_hex(&sha1), lower_hex(&sha512)] {
        assert!(!stderr_lower.contains(&hash), "hash on stderr");
        assert!(!stdout.contains(&hash), "hash on stdout");
    }

    let mut conn = SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(&path))
        .await
        .expect("reopen");
    let (sha1_tag, sha512_tag): (Vec<u8>, Vec<u8>) =
        sqlx::query_as("SELECT sha1_tag, sha512_tag FROM api_secret")
            .fetch_one(&mut conn)
            .await
            .expect("one stored secret");
    conn.close().await.expect("close");
    assert_eq!((sha1_tag.len(), sha512_tag.len()), (32, 32));
    let database = std::fs::read(&path).expect("database file");
    for plain in [secret.as_bytes(), sha1.as_slice(), sha512.as_slice()] {
        assert!(
            !database.windows(plain.len()).any(|window| window == plain),
            "the database holds keyed tags only"
        );
    }
}

#[test]
fn a_missing_database_exits_1_with_empty_stdout() {
    let data_dir = TempDir::new().expect("temp dir should be created");
    let output = reset_secret(data_dir.path());
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("does not exist"), "{stderr}");
    assert!(!data_dir.path().join(DATABASE_FILE_NAME).exists());
}
