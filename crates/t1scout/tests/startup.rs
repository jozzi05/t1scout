//! Binary startup tests: logging, configuration errors, database creation, migration failure, and shutdown.
#![allow(
    clippy::expect_used,
    clippy::panic,
    reason = "helpers outside #[test] fns; a failed expectation fails the test"
)]

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use sqlx::Connection;
use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection};
use tempfile::TempDir;

use t1scout::config::DATABASE_FILE_NAME;
use t1scout::store::Store;

const LISTEN_TIMEOUT: Duration = Duration::from_secs(30);
const LISTENING_MSG: &str = "t1scout server listening";

struct ServerGuard {
    child: Child,
    data_dir: TempDir,
}

impl Drop for ServerGuard {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Three valid, distinct test keys; they replace any key variables inherited from the developer's shell.
fn test_keys() -> [(&'static str, String); 3] {
    let key = |fill: u8| format!("{fill:02x}").repeat(32);
    [
        ("T1SCOUT_PEPPER", key(0x11)),
        ("T1SCOUT_ENCRYPTION_KEY", key(0x22)),
        ("T1SCOUT_JWT_KEY", key(0x33)),
    ]
}

fn spawn_server(configure: impl FnOnce(&mut Command, &TempDir)) -> ServerGuard {
    let data_dir = TempDir::new().expect("temp dir should be created");
    let mut command = Command::new(env!("CARGO_BIN_EXE_t1scout"));
    command
        .env("T1SCOUT_PORT", "0")
        .env("T1SCOUT_BIND_ADDRESS", "127.0.0.1")
        .env("T1SCOUT_DATA_DIR", data_dir.path())
        .env_remove("T1SCOUT_DATABASE_PATH")
        .env_remove("T1SCOUT_CLIENT_IP_SOURCE")
        .env_remove("T1SCOUT_LEGACY_FLAGS")
        .envs(test_keys())
        .env("NO_COLOR", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    configure(&mut command, &data_dir);
    let child = command.spawn().expect("t1scout binary should start");
    ServerGuard { child, data_dir }
}

fn wait_for_info_listening(child: &mut Child) -> String {
    wait_for_listening_lines(child)
        .pop()
        .expect("the listening line is the last line")
}

/// Every stdout line up to and including the INFO listening line.
fn wait_for_listening_lines(child: &mut Child) -> Vec<String> {
    let stdout = child.stdout.take().expect("stdout should be piped");
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let reader = BufReader::new(stdout);
        for line in reader.lines() {
            if tx.send(line).is_err() {
                break;
            }
        }
    });

    let mut lines = Vec::new();
    let deadline = Instant::now() + LISTEN_TIMEOUT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            panic!("timed out waiting for an INFO line containing {LISTENING_MSG:?}");
        }
        match rx.recv_timeout(remaining) {
            Ok(Ok(line)) => {
                let done = line.contains("INFO") && line.contains(LISTENING_MSG);
                lines.push(line);
                if done {
                    return lines;
                }
            }
            Ok(Err(err)) => panic!("failed to read server stdout: {err}"),
            Err(RecvTimeoutError::Timeout) => {
                panic!("timed out waiting for an INFO line containing {LISTENING_MSG:?}");
            }
            Err(RecvTimeoutError::Disconnected) => {
                panic!("server stdout closed before an INFO line containing {LISTENING_MSG:?}");
            }
        }
    }
}

fn extract_bound_addr(listening_line: &str) -> &str {
    let (_, rest) = listening_line
        .split_once("addr=")
        .expect("listening line should contain addr=");
    rest.split_whitespace()
        .next()
        .expect("addr= should be followed by socket address")
}

#[test]
fn unset_rust_log_logs_at_info() {
    let mut server = spawn_server(|command, _| {
        command.env_remove("RUST_LOG");
    });
    wait_for_info_listening(&mut server.child);
}

#[test]
fn invalid_rust_log_does_not_stop_startup() {
    let mut server = spawn_server(|command, _| {
        command.env("RUST_LOG", "t1scout=notalevel");
    });
    wait_for_info_listening(&mut server.child);
}

fn wait_for_exit(child: &mut Child) -> (ExitStatus, String, String) {
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let stdout_handle = thread::spawn(move || {
        let mut buf = String::new();
        if let Some(mut stdout) = stdout {
            stdout
                .read_to_string(&mut buf)
                .expect("stdout should be readable");
        }
        buf
    });
    let stderr_handle = thread::spawn(move || {
        let mut buf = String::new();
        if let Some(mut stderr) = stderr {
            stderr
                .read_to_string(&mut buf)
                .expect("stderr should be readable");
        }
        buf
    });

    let deadline = Instant::now() + LISTEN_TIMEOUT;
    let status = loop {
        if let Some(status) = child.try_wait().expect("try_wait should succeed") {
            break status;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for t1scout process to exit"
        );
        thread::sleep(Duration::from_millis(20));
    };

    let stdout_text = stdout_handle.join().expect("stdout reader should finish");
    let stderr_text = stderr_handle.join().expect("stderr reader should finish");
    (status, stdout_text, stderr_text)
}

#[test]
fn invalid_client_ip_source_exits_and_names_variable() {
    let mut server = spawn_server(|command, _| {
        command
            .env("T1SCOUT_CLIENT_IP_SOURCE", "NotASource")
            .stderr(Stdio::piped());
    });
    let (status, stdout, stderr) = wait_for_exit(&mut server.child);
    assert_eq!(status.code(), Some(2), "stderr: {stderr}");
    assert!(!stdout.contains(LISTENING_MSG), "{stdout}");
    assert!(stderr.contains("T1SCOUT_CLIENT_IP_SOURCE"), "{stderr}");
}

#[test]
fn startup_line_shows_bind_header_timeout_grace_and_ip_source() {
    let mut server = spawn_server(|command, _| {
        command.env("T1SCOUT_CLIENT_IP_SOURCE", "RightmostXForwardedFor");
    });
    let line = wait_for_info_listening(&mut server.child);
    assert!(line.contains("addr=127.0.0.1:"), "{line}");
    assert!(line.contains("header_read_timeout_secs=10"), "{line}");
    assert!(line.contains("shutdown_grace_secs=8"), "{line}");
    assert!(
        line.contains("client_ip_source=RightmostXForwardedFor"),
        "{line}"
    );
}

#[test]
fn invalid_port_env_exits_with_code_2_and_names_variable() {
    let mut server = spawn_server(|command, _| {
        command.env("T1SCOUT_PORT", "abc").stderr(Stdio::piped());
    });
    let (status, stdout, stderr) = wait_for_exit(&mut server.child);

    assert_eq!(
        status.code(),
        Some(2),
        "expected exit code 2, stderr: {stderr}"
    );
    assert!(
        !stdout.contains(LISTENING_MSG),
        "server should not start listening on invalid config: {stdout}"
    );
    assert!(
        stderr.contains("T1SCOUT_PORT"),
        "stderr should name T1SCOUT_PORT: {stderr}"
    );
}

#[test]
fn help_lists_all_env_vars() {
    let mut server = spawn_server(|command, _| {
        command.arg("--help").stderr(Stdio::piped());
    });
    let (status, stdout, stderr) = wait_for_exit(&mut server.child);

    assert!(
        status.success(),
        "expected --help to exit 0, got {status}, stderr: {stderr}"
    );
    for var in [
        "T1SCOUT_BIND_ADDRESS",
        "T1SCOUT_PORT",
        "T1SCOUT_DATA_DIR",
        "T1SCOUT_DATABASE_PATH",
        "T1SCOUT_CLIENT_IP_SOURCE",
        "T1SCOUT_PEPPER",
        "T1SCOUT_ENCRYPTION_KEY",
        "T1SCOUT_JWT_KEY",
        "T1SCOUT_LEGACY_FLAGS",
    ] {
        let expected = format!("[env: {var}");
        assert!(
            stdout.contains(&expected),
            "stdout should contain {expected:?}:\n{stdout}"
        );
    }
}

#[test]
fn help_does_not_show_key_values() {
    let mut server = spawn_server(|command, _| {
        command.arg("--help").stderr(Stdio::piped());
    });
    let (status, stdout, stderr) = wait_for_exit(&mut server.child);

    assert!(status.success(), "expected --help to exit 0, got {status}");
    let output = format!("{stdout}{stderr}");
    for (var, value) in test_keys() {
        assert!(output.contains(var), "help should list {var}");
        assert!(!output.contains(&value), "help shows the value of {var}");
        assert!(!output.contains(&value[..8]), "help shows part of {var}");
    }
}

#[test]
fn data_dir_creates_default_sqlite_file_and_serves_healthz() {
    let mut server = spawn_server(|_, _| {});
    let line = wait_for_info_listening(&mut server.child);
    let addr = extract_bound_addr(&line);

    let db_path = server.data_dir.path().join(DATABASE_FILE_NAME);
    assert!(
        db_path.is_file(),
        "expected database file at {}",
        db_path.display()
    );

    let mut stream = TcpStream::connect(addr).expect("should connect to listening server");
    stream
        .write_all(b"GET /healthz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .expect("should write HTTP request");
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .expect("should read HTTP response");
    assert!(
        response.starts_with("HTTP/1.1 200 OK\r\n"),
        "expected 200 OK, got: {response}"
    );
    let (_, body) = response
        .split_once("\r\n\r\n")
        .expect("response should have HTTP headers and body");
    let json: serde_json::Value = serde_json::from_str(body).expect("body should be valid JSON");
    assert_eq!(json, serde_json::json!({ "status": "ok" }));
}

#[test]
fn database_path_override_creates_file_there_and_not_in_data_dir() {
    let override_root = TempDir::new().expect("override temp dir should be created");
    let custom_db = override_root.path().join("sub").join("x.sqlite");

    let mut server = spawn_server(|command, _| {
        command.env("T1SCOUT_DATABASE_PATH", &custom_db);
    });
    wait_for_info_listening(&mut server.child);

    assert!(
        custom_db.is_file(),
        "expected overridden database at {}",
        custom_db.display()
    );
    let default_db = server.data_dir.path().join(DATABASE_FILE_NAME);
    assert!(
        !default_db.exists(),
        "default database path {} should not be created when overridden",
        default_db.display()
    );
}

#[test]
fn database_path_under_regular_file_exits_nonzero_with_message() {
    let blocker_root = TempDir::new().expect("temp dir should be created");
    let blocker = blocker_root.path().join("not_a_dir");
    fs::write(&blocker, b"file").expect("should create blocker file");
    let bad_db = blocker.join(DATABASE_FILE_NAME);

    let mut server = spawn_server(|command, _| {
        command
            .env("T1SCOUT_DATABASE_PATH", &bad_db)
            .stderr(Stdio::piped());
    });
    let (status, stdout, stderr) = wait_for_exit(&mut server.child);

    assert!(
        !status.success(),
        "expected non-zero exit status, got {status}"
    );
    assert!(
        !stdout.contains(LISTENING_MSG),
        "server should not listen when database cannot be opened: {stdout}"
    );
    let blocker_str = blocker.display().to_string();
    assert!(
        stderr.contains(&blocker_str),
        "stderr should name the path {blocker_str:?}: {stderr}"
    );
    assert!(
        stderr.contains("cannot create") || stderr.contains("cannot open"),
        "stderr should say cannot create / cannot open: {stderr}"
    );
    assert!(
        stderr.contains("os error"),
        "stderr should include the underlying OS error cause: {stderr}"
    );
}

#[test]
fn tampered_migration_checksum_exits_nonzero_with_migration_message() {
    let dir = TempDir::new().expect("temp dir should be created");
    let db_path = dir.path().join(DATABASE_FILE_NAME);

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime should build");
    rt.block_on(async {
        let store = Store::open(&db_path).await.expect("store should open");
        store.close().await;

        let options = SqliteConnectOptions::new().filename(&db_path);
        let mut conn = SqliteConnection::connect_with(&options)
            .await
            .expect("raw connection should open");
        sqlx::query("UPDATE _sqlx_migrations SET checksum = X'00' WHERE version = 1")
            .execute(&mut conn)
            .await
            .expect("should tamper checksum");
        conn.close().await.expect("connection should close");
    });

    let mut server = spawn_server(|command, _| {
        command
            .env("T1SCOUT_DATA_DIR", dir.path())
            .stderr(Stdio::piped());
    });
    let (status, stdout, stderr) = wait_for_exit(&mut server.child);

    assert!(
        !status.success(),
        "expected non-zero exit status, got {status}"
    );
    assert!(
        !stdout.contains(LISTENING_MSG),
        "server should not listen when migration fails: {stdout}"
    );
    assert!(
        stderr.contains("database migration failed"),
        "stderr should say 'database migration failed': {stderr}"
    );
    assert!(
        stderr.contains("previously applied"),
        "stderr should include the migration error cause ('previously applied'): {stderr}"
    );
}

#[test]
fn unknown_id_is_logged_at_startup() {
    let dir = TempDir::new().expect("temp dir should be created");
    let db_path = dir.path().join(DATABASE_FILE_NAME);

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime should build");
    rt.block_on(async {
        let store = Store::open(&db_path).await.expect("store should open");
        store.close().await;

        let options = SqliteConnectOptions::new().filename(&db_path);
        let mut conn = SqliteConnection::connect_with(&options)
            .await
            .expect("raw connection should open");
        sqlx::query(
            "INSERT INTO ns_legacy_flags (id, enabled, changed_at, changed_by) VALUES ('v9.future', 1, 0, 'seed')",
        )
        .execute(&mut conn)
        .await
        .expect("unknown flag row should insert");
        conn.close().await.expect("connection should close");
    });

    let mut command = Command::new(env!("CARGO_BIN_EXE_t1scout"));
    command
        .env("T1SCOUT_PORT", "0")
        .env("T1SCOUT_BIND_ADDRESS", "127.0.0.1")
        .env("T1SCOUT_DATA_DIR", dir.path())
        .env_remove("T1SCOUT_DATABASE_PATH")
        .env_remove("T1SCOUT_CLIENT_IP_SOURCE")
        .env_remove("T1SCOUT_LEGACY_FLAGS")
        .envs(test_keys())
        .env("NO_COLOR", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = command.spawn().expect("t1scout binary should start");

    let stdout = child.stdout.take().expect("stdout should be piped");
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let reader = BufReader::new(stdout);
        for line in reader.lines() {
            if tx.send(line).is_err() {
                break;
            }
        }
    });

    let deadline = Instant::now() + LISTEN_TIMEOUT;
    let mut saw_unknown = false;
    let listening_line = loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            panic!("timed out waiting for an INFO line containing {LISTENING_MSG:?}");
        }
        match rx.recv_timeout(remaining) {
            Ok(Ok(line)) => {
                if line.contains("WARN")
                    && line.contains("ignoring unknown legacy flag")
                    && line.contains("v9.future")
                {
                    saw_unknown = true;
                }
                if line.contains("INFO") && line.contains(LISTENING_MSG) {
                    break line;
                }
            }
            Ok(Err(err)) => panic!("failed to read server stdout: {err}"),
            Err(RecvTimeoutError::Timeout) => {
                panic!("timed out waiting for an INFO line containing {LISTENING_MSG:?}");
            }
            Err(RecvTimeoutError::Disconnected) => {
                panic!("server stdout closed before an INFO line containing {LISTENING_MSG:?}");
            }
        }
    };
    assert!(
        saw_unknown,
        "startup log should name v9.future before the listening line"
    );

    let addr = extract_bound_addr(&listening_line);
    let mut stream = TcpStream::connect(addr).expect("should connect to listening server");
    stream
        .write_all(b"GET /api/x HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .expect("should write HTTP request");
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .expect("should read HTTP response");
    assert!(
        response.starts_with("HTTP/1.1 404"),
        "expected 404 for /api/x, got: {response}"
    );

    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(unix)]
#[test]
fn graceful_shutdown_on_sigterm_exits_zero() {
    let mut server = spawn_server(|command, _| {
        command.stderr(Stdio::piped());
    });
    wait_for_info_listening(&mut server.child);

    let pid = server.child.id();
    let kill_status = Command::new("sh")
        .args(["-c", &format!("kill -TERM {pid}")])
        .status()
        .expect("sh kill -TERM should run");
    assert!(kill_status.success(), "kill -TERM should succeed");

    let (status, _, stderr) = wait_for_exit(&mut server.child);
    assert!(
        status.success(),
        "expected exit 0 on SIGTERM, got {status}, stderr: {stderr}"
    );

    let wal_path = server
        .data_dir
        .path()
        .join(format!("{DATABASE_FILE_NAME}-wal"));
    let wal_len = match fs::metadata(&wal_path) {
        Ok(meta) => meta.len(),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => 0,
        Err(err) => panic!("failed to stat WAL file {}: {err}", wal_path.display()),
    };
    assert_eq!(
        wal_len,
        0,
        "expected {} to be absent or empty after graceful shutdown",
        wal_path.display()
    );
}

/// Start the binary on `data_dir` with `T1SCOUT_LEGACY_FLAGS=<value>`, return its stdout up to the listening
/// line, then stop it.
fn run_with_legacy_flags(data_dir: &TempDir, value: &str) -> Vec<String> {
    let mut server = spawn_server(|command, _| {
        command
            .env("T1SCOUT_DATA_DIR", data_dir.path())
            .env("T1SCOUT_LEGACY_FLAGS", value);
    });
    wait_for_listening_lines(&mut server.child)
}

/// `ns_legacy_flags` rows `(id, enabled)` and the `audit_log` rows `(actor_kind, action, target)`, by id.
type DbState = (Vec<(String, i64)>, Vec<(String, String, Option<String>)>);

fn read_flags_and_audit(data_dir: &TempDir) -> DbState {
    let db_path = data_dir.path().join(DATABASE_FILE_NAME);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime should build");
    rt.block_on(async {
        let options = SqliteConnectOptions::new().filename(&db_path);
        let mut conn = SqliteConnection::connect_with(&options)
            .await
            .expect("raw connection should open");
        let flags = sqlx::query_as("SELECT id, enabled FROM ns_legacy_flags ORDER BY id")
            .fetch_all(&mut conn)
            .await
            .expect("flag rows");
        let audit = sqlx::query_as("SELECT actor_kind, action, target FROM audit_log ORDER BY id")
            .fetch_all(&mut conn)
            .await
            .expect("audit rows");
        conn.close().await.expect("connection should close");
        (flags, audit)
    })
}

fn system_audit(target: &str) -> (String, String, Option<String>) {
    (
        "system".to_owned(),
        "legacy_flag".to_owned(),
        Some(target.to_owned()),
    )
}

#[test]
fn legacy_flags_env_is_applied_and_audited() {
    let data_dir = TempDir::new().expect("temp dir should be created");
    let lines = run_with_legacy_flags(&data_dir, "v1.entries.read,v1.entries.write");

    for id in ["v1", "v1.entries.read", "v1.entries.write"] {
        let changed = lines
            .iter()
            .filter(|line| {
                line.contains("legacy flag changed") && line.contains(&format!("flag_id=\"{id}\""))
            })
            .count();
        assert_eq!(changed, 1, "one change line for {id}: {lines:#?}");
    }
    let summary: Vec<&String> = lines
        .iter()
        .filter(|line| line.contains("served="))
        .collect();
    assert_eq!(summary.len(), 1, "one served line: {lines:#?}");
    let summary = summary[0];
    assert!(
        summary.contains("INFO") && summary.contains("legacy flags set from T1SCOUT_LEGACY_FLAGS"),
        "{summary}"
    );
    assert!(summary.contains("changed=3"), "{summary}");
    assert!(
        summary.contains(r#"served=["v1.entries.read", "v1.entries.write"]"#),
        "{summary}"
    );

    let (flags, audit) = read_flags_and_audit(&data_dir);
    assert_eq!(
        flags,
        vec![
            ("v1".to_owned(), 1),
            ("v1.entries.read".to_owned(), 1),
            ("v1.entries.write".to_owned(), 1),
        ]
    );
    assert_eq!(
        audit,
        vec![
            system_audit("v1"),
            system_audit("v1.entries.read"),
            system_audit("v1.entries.write"),
        ]
    );
}

#[test]
fn empty_legacy_flags_env_resets_every_switch() {
    let data_dir = TempDir::new().expect("temp dir should be created");
    run_with_legacy_flags(&data_dir, "v1.entries.read");
    let (_, first_audit) = read_flags_and_audit(&data_dir);

    let lines = run_with_legacy_flags(&data_dir, "");
    assert!(
        lines.iter().any(
            |line| line.contains("legacy flags set from T1SCOUT_LEGACY_FLAGS")
                && line.contains("changed=2")
                && line.contains("served=[]")
        ),
        "{lines:#?}"
    );
    let (flags, audit) = read_flags_and_audit(&data_dir);
    assert_eq!(
        flags,
        vec![("v1".to_owned(), 0), ("v1.entries.read".to_owned(), 0)]
    );
    let new: Vec<_> = audit.into_iter().skip(first_audit.len()).collect();
    assert_eq!(
        new,
        vec![system_audit("v1"), system_audit("v1.entries.read")]
    );
}

#[test]
fn unknown_legacy_flag_exits_with_code_2_and_names_the_variable() {
    let mut server = spawn_server(|command, _| {
        command
            .env("T1SCOUT_LEGACY_FLAGS", "v1.entry.read")
            .stderr(Stdio::piped());
    });
    let (status, stdout, stderr) = wait_for_exit(&mut server.child);
    assert_eq!(status.code(), Some(2), "stderr: {stderr}");
    assert!(!stdout.contains(LISTENING_MSG), "{stdout}");
    assert!(stderr.contains("T1SCOUT_LEGACY_FLAGS"), "{stderr}");
    assert!(stderr.contains("v1.entries.read"), "{stderr}");
    assert!(
        !server.data_dir.path().join(DATABASE_FILE_NAME).exists(),
        "the database must not be created for a refused setting"
    );
}
