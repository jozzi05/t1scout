#![allow(
    dead_code,
    clippy::expect_used,
    reason = "shared test helpers; not every integration test uses every helper"
)]

use axum::Router;
use tempfile::TempDir;

use secrecy::SecretString;
use t1scout::AppState;
use t1scout::ClientIpSource;
use t1scout::auth::{CredentialMac, bootstrap_api_secret};
use t1scout::config::DATABASE_FILE_NAME;
use t1scout::keys::{KeyInput, KeySources, Keys};
use t1scout::legacy::Flag;
use t1scout::store::Store;
use t1scout_core::time::EpochMillis;

/// Clock reading the helpers pass as `now` at startup.
pub const STARTUP_AT: EpochMillis = EpochMillis::new(1_768_464_000_000);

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
        let state = load_state(&store).await;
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

/// A generated 64-hex-digit key value (never a real key); `seed` picks a distinct value.
pub fn sample_hex(seed: u8) -> String {
    (0..32_u8)
        .map(|i| format!("{:02x}", seed.wrapping_mul(31).wrapping_add(i)))
        .collect()
}

/// Loads the app state the way `main` does, with a generated pepper and no API secret.
pub async fn load_state(store: &Store) -> AppState {
    load_state_with_flags(store, None, STARTUP_AT).await
}

/// Like [`load_state`], with the operator's `T1SCOUT_LEGACY_FLAGS` list (`None`: variable unset) and the
/// startup clock reading `now`.
pub async fn load_state_with_flags(
    store: &Store,
    listed: Option<&[Flag]>,
    now: EpochMillis,
) -> AppState {
    let hex = |seed: u8| Some(KeyInput::Text(SecretString::from(sample_hex(seed))));
    let keys = Keys::load(KeySources {
        pepper: hex(1),
        encryption: hex(2),
        jwt: hex(3),
    })
    .expect("generated keys should load");
    let mac = CredentialMac::new(keys.pepper()).expect("pepper should key HMAC");
    let api_secret = bootstrap_api_secret(store, &mac, None, now)
        .await
        .expect("API secret should load");
    AppState::load(
        store.clone(),
        mac,
        api_secret,
        std::sync::Arc::new(t1scout_core::clock::DriftWarner::new()),
        listed,
        now,
    )
    .await
    .expect("legacy flags should load")
}
