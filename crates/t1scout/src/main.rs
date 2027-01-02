use std::process::ExitCode;
use std::sync::Arc;

use tokio::net::TcpListener;

use t1scout::auth::{ApiSecretInput, ApiSecretSources, CredentialMac, bootstrap_api_secret};
use t1scout::config::Config;
use t1scout::keys::{KeySources, Keys};
use t1scout::store::Store;
use t1scout::{AppState, error_chain};
use t1scout_core::clock::{Clock, DriftWarner};

#[tokio::main]
async fn main() -> ExitCode {
    // Before tracing: clap errors need none, and the command decides where logs go.
    let mut config = Config::load().unwrap_or_else(|err| err.exit());

    if let Some(command) = config.command.take() {
        // Host commands keep stdout for what they print for the owner (such as a new secret).
        init_tracing(std::io::stderr);
        return t1scout::cli::run(
            command,
            config,
            &mut std::io::stdout(),
            &mut std::io::stderr(),
        )
        .await;
    }
    init_tracing(std::io::stdout);

    if let Err(err) = t1scout::ui::check_embedded() {
        let detail = error_chain(&err);
        tracing::error!(error = %detail, "cannot serve the web UI");
        eprintln!("cannot serve the web UI: {detail}");
        return ExitCode::FAILURE;
    }

    // Before the database: credential work needs the keys, and a bad key or API secret setting must not leave a
    // half-started server.
    // Moved out of `config`, so the decoded keys and the process environment are the only plaintext copies.
    let key_sources = KeySources {
        pepper: config.pepper.take(),
        encryption: config.encryption_key.take(),
        jwt: config.jwt_key.take(),
    };
    let keys = match Keys::load(key_sources) {
        Ok(keys) => keys,
        Err(err) => {
            let detail = error_chain(&err);
            tracing::error!(error = %detail, "invalid key settings");
            eprintln!("invalid key settings: {detail}");
            return ExitCode::FAILURE;
        }
    };
    let secret_sources = ApiSecretSources {
        value: config.api_secret.take(),
        file: config.api_secret_file.take(),
    };
    let api_secret_input = match ApiSecretInput::read(secret_sources).await {
        Ok(input) => input,
        Err(err) => {
            let detail = error_chain(&err);
            tracing::error!(error = %detail, "invalid API secret settings");
            eprintln!("invalid API secret settings: {detail}");
            return ExitCode::FAILURE;
        }
    };
    let credential_mac = match CredentialMac::new(keys.pepper()) {
        Ok(mac) => mac,
        Err(err) => {
            let detail = error_chain(&err);
            tracing::error!(error = %detail, "invalid key settings");
            eprintln!("invalid key settings: {detail}");
            return ExitCode::FAILURE;
        }
    };

    let database_path = config.database_path();
    let store = match Store::open(&database_path).await {
        Ok(store) => store,
        Err(err) => {
            let detail = error_chain(&err);
            tracing::error!(error = %detail, "failed to open database");
            eprintln!("{detail}");
            return ExitCode::FAILURE;
        }
    };

    let drift_warner = Arc::new(DriftWarner::new());
    // Catch a wrong boot clock, or stamps from the future left by a restore or import, before the first write.
    let now = Clock::System.now();
    match store.clock_health(now).await {
        Ok(health) => {
            drift_warner.warn_if_due(health, now);
        }
        Err(err) => {
            let detail = error_chain(&err);
            tracing::error!(error = %detail, "failed to read the change clock");
            eprintln!("{detail}");
            store.close().await;
            return ExitCode::FAILURE;
        }
    }

    let api_secret =
        match bootstrap_api_secret(&store, &credential_mac, api_secret_input, now).await {
            Ok(api_secret) => api_secret,
            Err(err) => {
                let detail = error_chain(&err);
                tracing::error!(error = %detail, "cannot set up the API secret");
                eprintln!("cannot set up the API secret: {detail}");
                store.close().await;
                return ExitCode::FAILURE;
            }
        };

    let state = match AppState::load(
        store.clone(),
        credential_mac,
        api_secret,
        Arc::clone(&drift_warner),
    )
    .await
    {
        Ok(state) => state,
        Err(err) => {
            let detail = error_chain(&err);
            tracing::error!(error = %detail, "failed to load legacy flags");
            eprintln!("{detail}");
            store.close().await;
            return ExitCode::FAILURE;
        }
    };

    let failure_flush = t1scout::auth::spawn_failure_flush(&state);

    let app = match t1scout::try_router(state, config.client_ip_source.clone()) {
        Ok(app) => app,
        Err(err) => {
            let detail = error_chain(&err);
            tracing::error!(error = %detail, "failed to build HTTP router");
            eprintln!("{detail}");
            store.close().await;
            return ExitCode::FAILURE;
        }
    };

    let addr = config.socket_addr();
    let listener = match TcpListener::bind(addr).await {
        Ok(listener) => listener,
        Err(err) => {
            let detail = error_chain(&err);
            tracing::error!(%addr, error = %detail, "failed to bind TCP listener");
            eprintln!("failed to bind TCP listener {addr}: {detail}");
            store.close().await;
            return ExitCode::FAILURE;
        }
    };

    let local_addr = listener.local_addr().unwrap_or(addr);
    // Install handlers before the listening line so SIGTERM right after startup shuts down gracefully.
    let shutdown = t1scout::shutdown_signal();
    tracing::info!(
        addr = %local_addr,
        data_dir = %config.data_dir.display(),
        database_path = %database_path.display(),
        header_read_timeout_secs = t1scout::HEADER_READ_TIMEOUT.as_secs(),
        shutdown_grace_secs = t1scout::SHUTDOWN_GRACE.as_secs(),
        client_ip_source = %config.client_ip_source,
        "t1scout server listening"
    );

    let result = t1scout::serve(listener, app, shutdown).await;

    // After the server stopped, so the last window is complete, and before the database closes.
    failure_flush
        .finish(t1scout::auth::FLUSH_ON_SHUTDOWN_TIMEOUT)
        .await;
    store.close().await;
    // Held for the server's lifetime: the pepper now lives in the `CredentialMac` inside `AppState`; #147 moves
    // the JWT key.
    drop(keys);

    if let Err(err) = result {
        tracing::error!(error = %err, "server exited with error");
        return ExitCode::FAILURE;
    }

    tracing::info!("t1scout server stopped");
    ExitCode::SUCCESS
}

fn init_tracing<W>(writer: W)
where
    W: for<'w> tracing_subscriber::fmt::MakeWriter<'w> + Send + Sync + 'static,
{
    // Invalid directives are skipped; an empty or unset value means info.
    let directive = std::env::var("RUST_LOG").unwrap_or_default();
    tracing_subscriber::fmt()
        .with_env_filter(t1scout::trace::log_filter(&directive))
        .with_writer(writer)
        .init();
}
