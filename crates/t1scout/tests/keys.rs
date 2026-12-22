//! Binary tests for key material: created at first start next to the database, refused when unsafe, and
//! never written to the logs.
#![cfg(unix)]
#![allow(
    clippy::expect_used,
    clippy::panic,
    reason = "helpers outside #[test] fns; a failed expectation fails the test"
)]

use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use tempfile::TempDir;

use t1scout::config::DATABASE_FILE_NAME;
use t1scout::keys::KEYS_DIR_NAME;

const TIMEOUT: Duration = Duration::from_secs(30);
const LISTENING_MSG: &[u8] = b"t1scout server listening";
const KEY_FILES: [&str; 3] = ["pepper.key", "encryption.key", "jwt.key"];

/// Output of one server run: stdout and stderr bytes, and the exit status if it exited by itself.
struct Run {
    output: Vec<u8>,
    stderr: String,
    status: Option<ExitStatus>,
}

fn command(data_dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_t1scout"));
    command
        .env("T1SCOUT_PORT", "0")
        .env("T1SCOUT_BIND_ADDRESS", "127.0.0.1")
        .env("T1SCOUT_DATA_DIR", data_dir)
        .env("RUST_LOG", "trace")
        .env("NO_COLOR", "1")
        .env_remove("T1SCOUT_DATABASE_PATH")
        .env_remove("T1SCOUT_PEPPER_FILE")
        .env_remove("T1SCOUT_ENCRYPTION_KEY_FILE")
        .env_remove("T1SCOUT_JWT_KEY_FILE")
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
    let mut child: Child = command.spawn().expect("t1scout binary should start");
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

    let deadline = Instant::now() + TIMEOUT;
    let status = loop {
        if rx.try_recv().is_ok() {
            child.kill().expect("server should be stoppable");
            child.wait().expect("server should be reaped");
            break None;
        }
        if let Some(status) = child.try_wait().expect("try_wait should succeed") {
            break Some(status);
        }
        assert!(Instant::now() < deadline, "timed out waiting for t1scout");
        thread::sleep(Duration::from_millis(20));
    };

    let mut output = stdout.join().expect("stdout reader should finish");
    let stderr = stderr.join().expect("stderr reader should finish");
    output.extend_from_slice(&stderr);
    Run {
        output,
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
        status,
    }
}

fn lower_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn assert_not_logged(output: &[u8], secret: &[u8]) {
    let hex = lower_hex(secret);
    assert!(!contains(output, hex.as_bytes()), "key logged as lower hex");
    assert!(
        !contains(output, hex.to_uppercase().as_bytes()),
        "key logged as upper hex"
    );
    assert!(!contains(output, secret), "key logged as raw bytes");
    assert!(
        !contains(output, format!("{secret:?}").as_bytes()),
        "key logged as a byte list"
    );
}

fn mode(path: &Path) -> u32 {
    fs::symlink_metadata(path)
        .expect("path should exist")
        .permissions()
        .mode()
        & 0o7777
}

#[test]
fn first_start_creates_owner_only_keys_next_to_the_database() {
    let data_dir = TempDir::new().expect("temp dir should be created");
    let run = run(command(data_dir.path()));
    assert!(run.status.is_none(), "server should listen: {}", run.stderr);

    let keys_dir = data_dir.path().join(KEYS_DIR_NAME);
    assert_eq!(mode(&keys_dir), 0o700);
    for name in KEY_FILES {
        let path = keys_dir.join(name);
        assert_eq!(mode(&path), 0o600, "{name}");
        assert_eq!(fs::read(&path).expect("key should be readable").len(), 32);
    }
    assert!(data_dir.path().join(DATABASE_FILE_NAME).is_file());
}

#[test]
fn keys_never_appear_in_logs() {
    let data_dir = TempDir::new().expect("temp dir should be created");
    let first = run(command(data_dir.path()));
    assert!(
        first.status.is_none(),
        "server should listen: {}",
        first.stderr
    );
    let second = run(command(data_dir.path()));
    assert!(
        second.status.is_none(),
        "server should listen: {}",
        second.stderr
    );
    assert!(
        contains(&first.output, b"created key files"),
        "trace logging should be on"
    );
    assert!(
        contains(&second.output, b"loaded key file"),
        "loaded key file should be captured"
    );

    for name in KEY_FILES {
        let key = fs::read(data_dir.path().join(KEYS_DIR_NAME).join(name))
            .expect("key should be readable");
        assert_not_logged(&first.output, &key);
        assert_not_logged(&second.output, &key);
    }
}

#[test]
fn malformed_key_file_is_refused_without_logging_it() {
    let data_dir = TempDir::new().expect("temp dir should be created");
    let secrets = TempDir::new().expect("temp dir should be created");
    // 64 characters, not hex: decodes to nothing, so only the content itself could leak.
    let content = "0123456789abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQR";
    let pepper = secrets.path().join("pepper");
    fs::write(&pepper, content).expect("secret should be written");

    let mut cmd = command(data_dir.path());
    cmd.env("T1SCOUT_PEPPER_FILE", &pepper);
    let run = run(cmd);

    let status = run.status.expect("server should exit");
    assert!(!status.success(), "expected a failure, got {status}");
    assert!(
        run.stderr.contains(&pepper.display().to_string()),
        "stderr should name the file: {}",
        run.stderr
    );
    assert!(!contains(&run.output, content.as_bytes()));
    assert!(!contains(&run.output, &content.as_bytes()[..16]));
    assert!(!data_dir.path().join(DATABASE_FILE_NAME).exists());
}

#[test]
fn key_readable_by_others_stops_startup_before_the_database() {
    let data_dir = TempDir::new().expect("temp dir should be created");
    let keys_dir = data_dir.path().join(KEYS_DIR_NAME);
    let sources = t1scout::keys::KeySources {
        keys_dir: keys_dir.clone(),
        pepper_file: None,
        encryption_key_file: None,
        jwt_key_file: None,
    };
    t1scout::keys::load_or_create(&sources).expect("keys should be created");
    let pepper = keys_dir.join("pepper.key");
    fs::set_permissions(&pepper, fs::Permissions::from_mode(0o644)).expect("mode should be set");

    let run = run(command(data_dir.path()));

    let status = run.status.expect("server should exit");
    assert!(!status.success(), "expected a failure, got {status}");
    assert!(
        run.stderr.contains(&pepper.display().to_string()),
        "stderr should name the file: {}",
        run.stderr
    );
    assert!(run.stderr.contains("chmod 600"), "{}", run.stderr);
    assert!(
        !data_dir.path().join(DATABASE_FILE_NAME).exists(),
        "the database must not be created"
    );
}
