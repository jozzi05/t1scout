use std::process::ExitCode;

use clap::Parser;
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::LevelFilter;

use t1scout::AppState;
use t1scout::config::Config;
use t1scout::keys::{self, KEYS_DIR_NAME, KeySources};
use t1scout::store::Store;

#[tokio::main]
async fn main() -> ExitCode {
    init_tracing();

    let config = Config::try_parse().unwrap_or_else(|err| err.exit());

    if let Err(err) = t1scout::ui::check_embedded() {
        let detail = report(&err);
        tracing::error!(error = %detail, "cannot serve the web UI");
        eprintln!("cannot serve the web UI: {detail}");
        return ExitCode::FAILURE;
    }

    // Before the database: credential work needs the keys, and a bad key must not leave a half-started server.
    let key_sources = KeySources {
        keys_dir: config.data_dir.join(KEYS_DIR_NAME),
        pepper_file: config.pepper_file.clone(),
        encryption_key_file: config.encryption_key_file.clone(),
        jwt_key_file: config.jwt_key_file.clone(),
    };
    let keys = match tokio::task::spawn_blocking(move || keys::load_or_create(&key_sources)).await {
        Ok(Ok(keys)) => keys,
        Ok(Err(err)) => {
            let detail = report(&err);
            tracing::error!(error = %detail, "cannot load the key files");
            eprintln!("cannot load the key files: {detail}");
            return ExitCode::FAILURE;
        }
        Err(err) => {
            let detail = report(&err);
            tracing::error!(error = %detail, "key loading task failed");
            eprintln!("key loading task failed: {detail}");
            return ExitCode::FAILURE;
        }
    };

    let database_path = config.database_path();
    let store = match Store::open(&database_path).await {
        Ok(store) => store,
        Err(err) => {
            let detail = report(&err);
            tracing::error!(error = %detail, "failed to open database");
            eprintln!("{detail}");
            return ExitCode::FAILURE;
        }
    };

    let addr = config.socket_addr();
    let listener = match TcpListener::bind(addr).await {
        Ok(listener) => listener,
        Err(err) => {
            let detail = report(&err);
            tracing::error!(%addr, error = %detail, "failed to bind TCP listener");
            eprintln!("failed to bind TCP listener {addr}: {detail}");
            store.close().await;
            return ExitCode::FAILURE;
        }
    };

    let local_addr = listener.local_addr().unwrap_or(addr);
    tracing::info!(
        addr = %local_addr,
        data_dir = %config.data_dir.display(),
        database_path = %database_path.display(),
        "t1scout server listening"
    );

    let result = t1scout::serve(
        listener,
        AppState::new(store.clone()),
        t1scout::shutdown_signal(),
    )
    .await;

    store.close().await;
    // Held for the server's lifetime; the first consumer (#142) moves it into `AppState`.
    drop(keys);

    if let Err(err) = result {
        tracing::error!(error = %err, "server exited with error");
        return ExitCode::FAILURE;
    }

    tracing::info!("t1scout server stopped");
    ExitCode::SUCCESS
}

fn report(err: &dyn std::error::Error) -> String {
    let mut out = err.to_string();
    let mut current = err.source();
    while let Some(source) = current {
        out.push_str(": ");
        out.push_str(&source.to_string());
        current = source.source();
    }
    out
}

fn init_tracing() {
    // Invalid directives are skipped with a note on stderr; an empty or unset value means info.
    let filter = EnvFilter::builder()
        .with_default_directive(LevelFilter::INFO.into())
        .from_env_lossy();
    tracing_subscriber::fmt().with_env_filter(filter).init();
}
