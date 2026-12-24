#![allow(
    dead_code,
    clippy::expect_used,
    reason = "shared test helpers; not every integration test uses every helper"
)]

use std::io::{self, Write};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::Request;
use tempfile::TempDir;
use tracing_subscriber::fmt::MakeWriter;

use t1scout::AppState;
use t1scout::TrustedProxies;
use t1scout::config::DATABASE_FILE_NAME;
use t1scout::store::Store;

/// Insert [`ConnectInfo`] for oneshot tests. Production connections get it from the serve loop.
pub fn with_connect_info(mut request: Request<Body>) -> Request<Body> {
    request
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::from((Ipv4Addr::LOCALHOST, 40000))));
    request
}

#[derive(Clone, Default)]
pub struct Capture(pub Arc<Mutex<Vec<u8>>>);

impl Write for Capture {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().expect("capture lock").extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Capture {
    type Writer = Self;
    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

pub fn capture_logs(level: tracing::Level) -> (Capture, tracing::subscriber::DefaultGuard) {
    let capture = Capture::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(capture.clone())
        .with_max_level(level)
        .with_ansi(false)
        .finish();
    (
        capture.clone(),
        tracing::subscriber::set_default(subscriber),
    )
}

pub fn captured(capture: &Capture) -> String {
    String::from_utf8(capture.0.lock().expect("capture lock").clone()).expect("utf-8 logs")
}

/// Per-test isolated storage environment. Keep alive for the duration of the test so the temporary
/// directory (and its SQLite database) stays on disk.
pub struct TestEnv {
    pub dir: TempDir,
    pub store: Store,
    state: AppState,
}

impl TestEnv {
    pub async fn new() -> Self {
        let dir = TempDir::new().expect("temp dir should be created");
        let path = dir.path().join(DATABASE_FILE_NAME);
        let store = Store::open(&path).await.expect("test store should open");
        let state = AppState::load(store.clone())
            .await
            .expect("legacy flags should load");
        Self { dir, store, state }
    }

    pub fn state(&self) -> AppState {
        self.state.clone()
    }

    pub fn router(&self) -> Router {
        t1scout::router(self.state())
    }

    pub fn router_with_ui(&self, ui: Router) -> Router {
        t1scout::router_with_ui(self.state(), ui, TrustedProxies::default())
    }
}
