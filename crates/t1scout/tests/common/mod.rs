#![allow(
    dead_code,
    clippy::expect_used,
    reason = "shared test helpers; not every integration test uses every helper"
)]

use axum::Router;
use tempfile::TempDir;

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
