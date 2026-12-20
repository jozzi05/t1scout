use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, TcpListener as StdTcpListener};
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use tokio::net::TcpListener;
use tokio::sync::oneshot;

use t1scout::config::{Config, ENV_BIND_ADDRESS, ENV_DATA_DIR, ENV_DATABASE_PATH, ENV_PORT};
use t1scout::healthcheck::{self, HealthcheckError};

fn config_for_port(port: u16) -> Config {
    Config {
        bind_addr: IpAddr::V4(Ipv4Addr::LOCALHOST),
        port,
        ..Config::default()
    }
}

fn t1scout_command() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_t1scout"));
    for var in [ENV_BIND_ADDRESS, ENV_PORT, ENV_DATA_DIR, ENV_DATABASE_PATH] {
        cmd.env_remove(var);
    }
    cmd
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn healthcheck_succeeds_against_running_server() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("should bind ephemeral port");
    let port = listener
        .local_addr()
        .expect("should have local addr")
        .port();

    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let server_task = tokio::spawn(async move {
        t1scout::serve(listener, async {
            let _ = shutdown_rx.await;
        })
        .await
    });

    let cfg = config_for_port(port);
    let result =
        tokio::task::spawn_blocking(move || healthcheck::check(&cfg, Duration::from_secs(2)))
            .await
            .expect("blocking task should not panic");
    assert!(result.is_ok(), "expected Ok, got {result:?}");

    shutdown_tx.send(()).expect("should send shutdown signal");
    server_task
        .await
        .expect("server task should not panic")
        .expect("server should shut down cleanly");
}

#[test]
fn healthcheck_returns_connect_error_for_closed_port() {
    let listener = StdTcpListener::bind("127.0.0.1:0").expect("should bind ephemeral port");
    let port = listener
        .local_addr()
        .expect("should have local addr")
        .port();
    drop(listener);

    let err = healthcheck::check(&config_for_port(port), Duration::from_secs(2))
        .expect_err("closed port should fail");
    assert!(
        matches!(err, HealthcheckError::Connect { .. }),
        "expected Connect error, got {err:?}"
    );
}

#[test]
fn healthcheck_returns_bad_status_for_503() {
    let listener = StdTcpListener::bind("127.0.0.1:0").expect("should bind ephemeral port");
    let port = listener
        .local_addr()
        .expect("should have local addr")
        .port();

    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("should accept connection");
        let mut req = [0u8; 256];
        let _ = stream.read(&mut req);
        stream
            .write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n")
            .expect("should write 503 response");
    });

    let err = healthcheck::check(&config_for_port(port), Duration::from_secs(2))
        .expect_err("503 response should fail");
    match err {
        HealthcheckError::BadStatus { line } => {
            assert_eq!(line, "HTTP/1.1 503 Service Unavailable");
        }
        other => panic!("expected BadStatus, got {other:?}"),
    }

    server.join().expect("server thread should not panic");
}

#[test]
fn healthcheck_times_out_against_silent_listener() {
    let listener = StdTcpListener::bind("127.0.0.1:0").expect("should bind ephemeral port");
    let port = listener
        .local_addr()
        .expect("should have local addr")
        .port();
    let (done_tx, done_rx) = mpsc::channel::<()>();

    let server = std::thread::spawn(move || {
        let (_stream, _) = listener.accept().expect("should accept connection");
        let _ = done_rx.recv();
    });

    let deadline = Duration::from_millis(250);
    let start = Instant::now();
    let err = healthcheck::check(&config_for_port(port), deadline)
        .expect_err("silent listener should time out");
    let elapsed = start.elapsed();

    let _ = done_tx.send(());
    server.join().expect("server thread should not panic");

    assert!(
        matches!(err, HealthcheckError::Timeout),
        "expected Timeout, got {err:?}"
    );
    assert!(
        elapsed < deadline * 2 + Duration::from_millis(100),
        "timeout took too long: {elapsed:?} for deadline {deadline:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn binary_healthcheck_exits_0_when_server_is_up() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("should bind ephemeral port");
    let port = listener
        .local_addr()
        .expect("should have local addr")
        .port();

    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let server_task = tokio::spawn(async move {
        t1scout::serve(listener, async {
            let _ = shutdown_rx.await;
        })
        .await
    });

    let output = tokio::task::spawn_blocking(move || {
        t1scout_command()
            .arg("healthcheck")
            .env(ENV_BIND_ADDRESS, "127.0.0.1")
            .env(ENV_PORT, port.to_string())
            .output()
            .expect("should run t1scout binary")
    })
    .await
    .expect("blocking task should not panic");

    shutdown_tx.send(()).expect("should send shutdown signal");
    server_task
        .await
        .expect("server task should not panic")
        .expect("server should shut down cleanly");

    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.stderr.is_empty(),
        "expected empty stderr, got: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn binary_healthcheck_exits_1_with_single_stderr_line_on_closed_port() {
    let listener = StdTcpListener::bind("127.0.0.1:0").expect("should bind ephemeral port");
    let port = listener
        .local_addr()
        .expect("should have local addr")
        .port();
    drop(listener);

    let output = t1scout_command()
        .arg("healthcheck")
        .env(ENV_BIND_ADDRESS, "127.0.0.1")
        .env(ENV_PORT, port.to_string())
        .output()
        .expect("should run t1scout binary");

    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(lines.len(), 1, "expected one stderr line, got: {stderr:?}");
    assert!(
        lines[0].contains("healthcheck failed:"),
        "expected failure prefix, got: {stderr:?}"
    );
}

#[test]
fn binary_healthcheck_exits_1_on_invalid_port_env() {
    let output = t1scout_command()
        .arg("healthcheck")
        .env(ENV_PORT, "not-a-port")
        .output()
        .expect("should run t1scout binary");

    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(lines.len(), 1, "expected one stderr line, got: {stderr:?}");
    assert!(
        stderr.contains(ENV_PORT),
        "expected {ENV_PORT} in stderr, got: {stderr:?}"
    );
}

#[test]
fn binary_unknown_arg_exits_2_with_usage() {
    for args in [&["--unknown"][..], &["healthcheck", "extra"][..]] {
        let output = t1scout_command()
            .args(args)
            .output()
            .expect("should run t1scout binary");

        assert_eq!(output.status.code(), Some(2), "args: {args:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        let lines: Vec<&str> = stderr.lines().collect();
        assert_eq!(lines.len(), 1, "expected one usage line, got: {stderr:?}");
        assert!(
            stderr.contains("usage:"),
            "expected usage message, got: {stderr:?}"
        );
    }
}
