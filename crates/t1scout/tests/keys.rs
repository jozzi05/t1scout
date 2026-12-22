//! Binary tests for key material: read from the environment only, checked before the database is opened, and
//! never written to the output.
#![allow(
    clippy::expect_used,
    clippy::panic,
    reason = "helpers outside #[test] fns; a failed expectation fails the test"
)]

use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use tempfile::TempDir;

use t1scout::config::DATABASE_FILE_NAME;

const TIMEOUT: Duration = Duration::from_secs(30);
const LISTENING_MSG: &[u8] = b"t1scout server listening";
const PEPPER: &str = "T1SCOUT_PEPPER";
const ENCRYPTION: &str = "T1SCOUT_ENCRYPTION_KEY";
const JWT: &str = "T1SCOUT_JWT_KEY";
const OPENSSL: &str = "openssl rand -hex 32";

/// Output of one server run: stdout and stderr bytes, and the exit status if it exited by itself.
struct Run {
    output: Vec<u8>,
    stderr: String,
    status: Option<ExitStatus>,
}

/// The server with trace logging and no key variables; each test sets the ones it needs.
fn command(data_dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_t1scout"));
    command
        .env("T1SCOUT_PORT", "0")
        .env("T1SCOUT_BIND_ADDRESS", "127.0.0.1")
        .env("T1SCOUT_DATA_DIR", data_dir)
        .env("RUST_LOG", "trace")
        .env("NO_COLOR", "1")
        .env_remove("T1SCOUT_DATABASE_PATH")
        .env_remove(PEPPER)
        .env_remove(ENCRYPTION)
        .env_remove(JWT)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

/// Distinct, recognisable key bytes per seed.
fn sample(seed: u8) -> [u8; 32] {
    std::array::from_fn(|i| {
        seed.wrapping_mul(31)
            .wrapping_add(u8::try_from(i).expect("index fits in u8"))
    })
}

fn lower_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `command` with all three keys set to valid, distinct values.
fn with_valid_keys(data_dir: &Path) -> Command {
    let mut command = command(data_dir);
    command
        .env(PEPPER, lower_hex(&sample(1)))
        .env(ENCRYPTION, lower_hex(&sample(2)))
        .env(JWT, lower_hex(&sample(3)));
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
    // Signals once on the listening line; dropping `tx` at end of output tells the process has exited.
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

    let mut output = stdout.join().expect("stdout reader should finish");
    let stderr = stderr.join().expect("stderr reader should finish");
    output.extend_from_slice(&stderr);
    Run {
        output,
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
        status: (!listening).then_some(status),
    }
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

/// The run exited with a failure and left no database behind.
fn assert_refused(out: &Run, data_dir: &Path) {
    let status = out.status.expect("server should exit");
    assert!(!status.success(), "expected a failure, got {status}");
    assert!(
        !data_dir.join(DATABASE_FILE_NAME).exists(),
        "the database must not be created"
    );
}

#[test]
fn invalid_keys_never_create_the_database() {
    // All missing.
    let data_dir = TempDir::new().expect("temp dir should be created");
    let out = run(command(data_dir.path()));
    assert_refused(&out, data_dir.path());
    assert!(
        out.stderr
            .contains(&format!("missing {PEPPER}, {ENCRYPTION}, {JWT}")),
        "{}",
        out.stderr
    );
    assert!(out.stderr.contains(OPENSSL), "{}", out.stderr);

    // One malformed.
    let data_dir = TempDir::new().expect("temp dir should be created");
    let mut cmd = with_valid_keys(data_dir.path());
    cmd.env(PEPPER, "zz".repeat(32));
    let out = run(cmd);
    assert_refused(&out, data_dir.path());
    assert!(
        out.stderr.contains(&format!("malformed {PEPPER} ")),
        "{}",
        out.stderr
    );
    assert!(out.stderr.contains(OPENSSL), "{}", out.stderr);

    // Two equal.
    let data_dir = TempDir::new().expect("temp dir should be created");
    let mut cmd = with_valid_keys(data_dir.path());
    cmd.env(JWT, lower_hex(&sample(1)));
    let out = run(cmd);
    assert_refused(&out, data_dir.path());
    assert!(
        out.stderr
            .contains(&format!("{PEPPER} and {JWT} hold the same key")),
        "{}",
        out.stderr
    );
    assert!(out.stderr.contains(OPENSSL), "{}", out.stderr);
    assert_not_logged(&out.output, &sample(1));
}

#[test]
fn malformed_key_stops_startup_without_logging_it() {
    let data_dir = TempDir::new().expect("temp dir should be created");
    // 64 characters, not hex: decodes to nothing, so only the value itself could leak.
    let value = "0123456789abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQR";
    let mut cmd = with_valid_keys(data_dir.path());
    cmd.env(ENCRYPTION, value);
    let out = run(cmd);

    assert_refused(&out, data_dir.path());
    assert!(
        out.stderr.contains(&format!("malformed {ENCRYPTION} ")),
        "{}",
        out.stderr
    );
    assert!(!contains(&out.output, value.as_bytes()));
    assert!(!contains(&out.output, &value.as_bytes()[..16]));
    for seed in [1, 3] {
        assert_not_logged(&out.output, &sample(seed));
    }
}

#[test]
fn valid_keys_start_and_never_appear_in_logs() {
    let data_dir = TempDir::new().expect("temp dir should be created");
    let out = run(with_valid_keys(data_dir.path()));
    assert!(out.status.is_none(), "server should listen: {}", out.stderr);
    assert!(
        contains(&out.output, b"TRACE") || contains(&out.output, b"DEBUG"),
        "trace logging should be on"
    );
    for seed in 1..=3 {
        assert_not_logged(&out.output, &sample(seed));
    }
}

#[test]
fn empty_key_counts_as_missing() {
    let data_dir = TempDir::new().expect("temp dir should be created");
    let mut cmd = with_valid_keys(data_dir.path());
    cmd.env(JWT, "");
    let out = run(cmd);
    assert_refused(&out, data_dir.path());
    assert!(
        out.stderr.contains(&format!("missing {JWT};")),
        "{}",
        out.stderr
    );
    assert!(!out.stderr.contains("malformed"), "{}", out.stderr);
}

#[cfg(unix)]
#[test]
fn non_utf8_key_is_named_and_not_echoed() {
    use std::os::unix::ffi::OsStrExt;

    let data_dir = TempDir::new().expect("temp dir should be created");
    // 64 bytes: valid hex except for two bytes that are not UTF-8.
    let mut value = lower_hex(&sample(9)).into_bytes();
    value[10] = 0xff;
    value[11] = 0xfe;
    let mut cmd = with_valid_keys(data_dir.path());
    cmd.env(ENCRYPTION, OsStr::from_bytes(&value));
    let out = run(cmd);

    assert_refused(&out, data_dir.path());
    assert!(
        out.stderr.contains(&format!("malformed {ENCRYPTION} ")),
        "{}",
        out.stderr
    );
    assert!(!contains(&out.output, &value));
    assert!(!contains(&out.output, &value[..10]), "prefix echoed");
    assert!(!contains(&out.output, &value[12..]), "suffix echoed");
}

#[test]
fn help_and_version_run_without_keys() {
    for flag in ["--help", "--version"] {
        let data_dir = TempDir::new().expect("temp dir should be created");
        let mut cmd = command(data_dir.path());
        cmd.arg(flag);
        let out = run(cmd);
        let status = out.status.expect("t1scout should exit");
        assert!(status.success(), "{flag}: {status}, {}", out.stderr);
        assert!(!data_dir.path().join(DATABASE_FILE_NAME).exists());
    }
}

#[test]
fn key_on_the_command_line_is_refused_even_when_the_env_var_is_set() {
    let data_dir = TempDir::new().expect("temp dir should be created");
    let other = lower_hex(&sample(4));
    let mut cmd = with_valid_keys(data_dir.path());
    cmd.args(["--jwt-key", &other]);
    let out = run(cmd);

    let status = out.status.expect("server should exit");
    assert_eq!(status.code(), Some(2), "{}", out.stderr);
    assert!(out.stderr.contains(JWT), "{}", out.stderr);
    assert!(!data_dir.path().join(DATABASE_FILE_NAME).exists());
    for seed in 1..=4 {
        assert_not_logged(&out.output, &sample(seed));
    }
}
