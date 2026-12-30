//! Binary tests for the legacy API secret: stored on the first start, ignored (and logged) when a later value
//! differs, refused when too short for a new secret, and never written to the output.
#![allow(
    clippy::expect_used,
    clippy::panic,
    reason = "helpers outside #[test] fns; a failed expectation fails the test"
)]

use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use tempfile::TempDir;

mod common;
use common::sample_hex;

const TIMEOUT: Duration = Duration::from_secs(30);
const LISTENING_MSG: &[u8] = b"t1scout server listening";
const API_SECRET: &str = "API_SECRET";
const API_SECRET_FILE: &str = "API_SECRET_FILE";

/// Generated test values, never real secrets.
const S32: &str = "generated-test-secret-0123456789";
const S32_SHA1: &str = "ae5ad01564a6e3940e2e88bcb2ab6a28add295cb";
const S32_SHA512: &str = "cf8d2797134d8a6e53822ec1143ccdb31fc5e5c874f84b3492f1c82d9fc11ef1\
                          ea965862f89d3d591fdd4bc86ed488034acb589492e64bb103588216ea5116c1";
const OTHER: &str = "generated-other-secret-987654321";
const S31: &str = "generated-test-secret-012345678";

struct Run {
    output: String,
    stderr: String,
    status: Option<ExitStatus>,
}

/// The server with trace logging, valid keys and no API-secret variables.
fn command(data_dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_t1scout"));
    command
        .env("T1SCOUT_PORT", "0")
        .env("T1SCOUT_BIND_ADDRESS", "127.0.0.1")
        .env("T1SCOUT_DATA_DIR", data_dir)
        .env("T1SCOUT_PEPPER", sample_hex(1))
        .env("T1SCOUT_ENCRYPTION_KEY", sample_hex(2))
        .env("T1SCOUT_JWT_KEY", sample_hex(3))
        .env("RUST_LOG", "trace")
        .env("NO_COLOR", "1")
        .env_remove("T1SCOUT_DATABASE_PATH")
        .env_remove(API_SECRET)
        .env_remove(API_SECRET_FILE)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

fn collect(mut reader: impl Read + Send + 'static) -> JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut buf = Vec::new();
        reader
            .read_to_end(&mut buf)
            .expect("output should be readable");
        buf
    })
}

/// Runs the server until it listens (then stops it) or until it exits by itself.
fn run(mut command: Command) -> Run {
    let mut child = command.spawn().expect("t1scout binary should start");
    let stdout = child.stdout.take().expect("stdout should be piped");
    let stderr = collect(child.stderr.take().expect("stderr should be piped"));
    let (tx, rx) = mpsc::channel();
    let stdout = thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut all = Vec::new();
        let mut line = Vec::new();
        while reader
            .read_until(b'\n', &mut line)
            .expect("stdout should be readable")
            > 0
        {
            if line
                .windows(LISTENING_MSG.len())
                .any(|w| w == LISTENING_MSG)
            {
                let _ = tx.send(());
            }
            all.append(&mut line);
        }
        all
    });

    let listening = match rx.recv_timeout(TIMEOUT) {
        Ok(()) => true,
        Err(RecvTimeoutError::Disconnected) => false,
        Err(RecvTimeoutError::Timeout) => {
            let _ = child.kill();
            panic!("timed out waiting for t1scout to listen or exit");
        }
    };
    if listening {
        child.kill().expect("server should be stoppable");
    }
    let status = child.wait().expect("server should be reaped");
    let stdout = stdout.join().expect("stdout reader should finish");
    let stderr = stderr.join().expect("stderr reader should finish");
    let stderr = String::from_utf8_lossy(&stderr).into_owned();
    Run {
        output: format!("{}{stderr}", String::from_utf8_lossy(&stdout)),
        stderr,
        status: (!listening).then_some(status),
    }
}

fn assert_not_logged(out: &Run) {
    for needle in [
        S32.to_owned(),
        S32_SHA1.to_owned(),
        S32_SHA1.to_uppercase(),
        S32_SHA512.to_owned(),
        S32_SHA512.to_uppercase(),
        OTHER.to_owned(),
        S31.to_owned(),
    ] {
        assert!(!out.output.contains(&needle), "logged {needle:?}");
    }
}

fn assert_listening(out: &Run) {
    assert!(out.status.is_none(), "server should listen: {}", out.stderr);
}

#[test]
fn secret_is_stored_once_and_later_values_are_reported() {
    let data_dir = TempDir::new().expect("temp dir should be created");
    let secret_file = data_dir.path().join("api_secret");
    std::fs::write(&secret_file, format!("{S32}\n")).expect("secret file");

    let mut first = command(data_dir.path());
    first.env(API_SECRET_FILE, &secret_file);
    let out = run(first);
    assert_listening(&out);
    assert!(
        out.output
            .contains("API secret stored from API_SECRET_FILE"),
        "{}",
        out.output
    );
    assert_not_logged(&out);

    let mut different = command(data_dir.path());
    different.env(API_SECRET, OTHER);
    let out = run(different);
    assert_listening(&out);
    assert!(
        out.output
            .contains("API_SECRET differs from the stored API secret and is ignored"),
        "{}",
        out.output
    );
    assert!(!out.output.contains("API secret stored"), "{}", out.output);
    assert_not_logged(&out);

    let mut same = command(data_dir.path());
    same.env(API_SECRET, S32);
    let out = run(same);
    assert_listening(&out);
    assert!(
        out.output.contains("API_SECRET is still set"),
        "{}",
        out.output
    );
    assert_not_logged(&out);
}

#[test]
fn short_new_secret_stops_startup() {
    let data_dir = TempDir::new().expect("temp dir should be created");
    let mut cmd = command(data_dir.path());
    cmd.env(API_SECRET, S31);
    let out = run(cmd);
    let status = out.status.expect("server should exit");
    assert!(!status.success(), "expected a failure, got {status}");
    assert!(
        out.stderr
            .contains("API_SECRET must be at least 32 characters"),
        "{}",
        out.stderr
    );
    assert_not_logged(&out);
}
