#![allow(
    dead_code,
    clippy::expect_used,
    reason = "shared test helpers; not every integration test uses every helper"
)]

use std::io::{self, Write};
use std::sync::{Arc, LazyLock, Mutex};

use axum::Router;
use tempfile::TempDir;
use tracing_subscriber::fmt::MakeWriter;

use t1scout::AppState;
use t1scout::ClientIpSource;
use t1scout::config::DATABASE_FILE_NAME;
use t1scout::store::Store;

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
        t1scout::try_router(self.state(), ClientIpSource::ConnectInfo).expect("router should build")
    }

    pub fn router_with_ui(&self, ui: Router) -> Router {
        t1scout::try_router_with_ui(self.state(), ui, ClientIpSource::ConnectInfo)
            .expect("router should build")
    }
}

/// In-memory log sink for tests.
#[derive(Clone, Default)]
pub struct Capture(Arc<Mutex<Vec<u8>>>);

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

impl Capture {
    pub fn text(&self) -> String {
        String::from_utf8(self.0.lock().expect("capture lock").clone()).expect("utf-8 logs")
    }
}

/// Works around tracing-core's `has_just_one` interest race with thread-local defaults; must live
/// for the whole process (keeps >= 2 dispatchers registered so interest is combined over all
/// dispatchers → `sometimes`). A thread could take the just-one path at the exact moment this
/// static is first created, only on the first capture per binary; closing that needs pre-harness
/// code, which is not justified.
static KEEP_REBUILDER: LazyLock<tracing::Dispatch> =
    LazyLock::new(|| tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default()));

/// Plain-text DEBUG logs written on this thread while the returned guard is alive.
pub fn capture_logs() -> (Capture, tracing::subscriber::DefaultGuard) {
    LazyLock::force(&KEEP_REBUILDER);
    let capture = Capture::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(capture.clone())
        .with_max_level(tracing::Level::DEBUG)
        .with_ansi(false)
        .finish();
    (capture, tracing::subscriber::set_default(subscriber))
}
