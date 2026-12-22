//! Signal-handler registration for graceful shutdown.
//!
//! This must stay the only test in its own binary: it delivers SIGTERM and SIGINT to this process,
//! which would kill the process if `shutdown_signal` had not installed both handlers.
#![cfg(unix)]
#![allow(clippy::expect_used, reason = "a failed expectation fails the test")]

use std::process::Command;
use std::time::Duration;

#[tokio::test]
async fn shutdown_signal_installs_handlers_before_the_future_is_polled() {
    let shutdown = t1scout::shutdown_signal();

    let pid = std::process::id();
    let term_status = Command::new("sh")
        .args(["-c", &format!("kill -TERM {pid}")])
        .status()
        .expect("sh kill -TERM should run");
    assert!(term_status.success(), "kill -TERM should succeed");

    let int_status = Command::new("sh")
        .args(["-c", &format!("kill -INT {pid}")])
        .status()
        .expect("sh kill -INT should run");
    assert!(int_status.success(), "kill -INT should succeed");

    tokio::time::timeout(Duration::from_secs(5), shutdown)
        .await
        .expect("shutdown_signal should resolve after SIGTERM and SIGINT");
}
