use std::process::ExitCode;

use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::LevelFilter;

use t1scout::config::Config;

#[tokio::main]
async fn main() -> ExitCode {
    init_tracing();

    let config = match Config::from_env() {
        Ok(config) => config,
        Err(err) => {
            tracing::error!(error = %err, "invalid configuration");
            return ExitCode::FAILURE;
        }
    };

    if let Err(err) = t1scout::ui::check_embedded() {
        tracing::error!(error = %err, "cannot serve the web UI");
        return ExitCode::FAILURE;
    }

    let addr = config.socket_addr();
    let listener = match TcpListener::bind(addr).await {
        Ok(listener) => listener,
        Err(err) => {
            tracing::error!(%addr, error = %err, "failed to bind TCP listener");
            return ExitCode::FAILURE;
        }
    };

    let local_addr = listener.local_addr().unwrap_or(addr);
    tracing::info!(
        addr = %local_addr,
        data_dir = %config.data_dir.display(),
        database_path = %config.database_path.display(),
        "t1scout server listening"
    );

    if let Err(err) = t1scout::serve(listener, t1scout::shutdown_signal()).await {
        tracing::error!(error = %err, "server exited with error");
        return ExitCode::FAILURE;
    }

    tracing::info!("t1scout server stopped");
    ExitCode::SUCCESS
}

fn init_tracing() {
    // Invalid directives are skipped with a note on stderr; an empty or unset value means info.
    let filter = EnvFilter::builder()
        .with_default_directive(LevelFilter::INFO.into())
        .from_env_lossy();
    tracing_subscriber::fmt().with_env_filter(filter).init();
}
