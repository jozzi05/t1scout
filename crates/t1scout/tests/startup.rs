//! Startup logging: unset `RUST_LOG` logs at info, and an invalid value does not stop the server.
#![allow(
    clippy::expect_used,
    clippy::panic,
    reason = "helpers outside #[test] fns; a failed expectation fails the test"
)]

use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

const LISTEN_TIMEOUT: Duration = Duration::from_secs(30);
const LISTENING_MSG: &str = "t1scout server listening";

struct KillOnDrop(Child);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn spawn_server(configure: impl FnOnce(&mut Command)) -> KillOnDrop {
    let mut command = Command::new(env!("CARGO_BIN_EXE_t1scout"));
    command
        .env("T1SCOUT_PORT", "0")
        .env("T1SCOUT_BIND_ADDRESS", "127.0.0.1")
        .env("T1SCOUT_DATA_DIR", env!("CARGO_TARGET_TMPDIR"))
        .env_remove("T1SCOUT_DATABASE_PATH")
        .env("NO_COLOR", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    configure(&mut command);
    let child = command.spawn().expect("t1scout binary should start");
    KillOnDrop(child)
}

fn wait_for_info_listening(child: &mut Child) {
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
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            panic!("timed out waiting for an INFO line containing {LISTENING_MSG:?}");
        }
        match rx.recv_timeout(remaining) {
            Ok(Ok(line)) => {
                if line.contains("INFO") && line.contains(LISTENING_MSG) {
                    return;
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

#[test]
fn unset_rust_log_logs_at_info() {
    let mut child = spawn_server(|command| {
        command.env_remove("RUST_LOG");
    });
    wait_for_info_listening(&mut child.0);
}

#[test]
fn invalid_rust_log_does_not_stop_startup() {
    let mut child = spawn_server(|command| {
        command.env("RUST_LOG", "t1scout=notalevel");
    });
    wait_for_info_listening(&mut child.0);
}

fn wait_for_exit(child: &mut Child) -> (ExitStatus, String, String) {
    let mut stdout = child.stdout.take().expect("stdout should be piped");
    let mut stderr = child.stderr.take().expect("stderr should be piped");
    let stdout_handle = thread::spawn(move || {
        let mut buf = String::new();
        stdout
            .read_to_string(&mut buf)
            .expect("stdout should be readable");
        buf
    });
    let stderr_handle = thread::spawn(move || {
        let mut buf = String::new();
        stderr
            .read_to_string(&mut buf)
            .expect("stderr should be readable");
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
fn invalid_port_env_exits_with_code_2_and_names_variable() {
    let mut child = spawn_server(|command| {
        command.env("T1SCOUT_PORT", "abc").stderr(Stdio::piped());
    });
    let (status, stdout, stderr) = wait_for_exit(&mut child.0);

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
    let mut child = spawn_server(|command| {
        command.arg("--help").stderr(Stdio::piped());
    });
    let (status, stdout, stderr) = wait_for_exit(&mut child.0);

    assert!(
        status.success(),
        "expected --help to exit 0, got {status}, stderr: {stderr}"
    );
    for var in [
        "T1SCOUT_BIND_ADDRESS",
        "T1SCOUT_PORT",
        "T1SCOUT_DATA_DIR",
        "T1SCOUT_DATABASE_PATH",
    ] {
        let expected = format!("[env: {var}");
        assert!(
            stdout.contains(&expected),
            "stdout should contain {expected:?}:\n{stdout}"
        );
    }
}
