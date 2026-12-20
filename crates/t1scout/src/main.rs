use std::process::ExitCode;

use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

use t1scout::config::Config;

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    match (args.next(), args.next()) {
        (None, None) => run_server(),
        (Some(arg), None) if arg == "healthcheck" => match t1scout::healthcheck::run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("healthcheck failed: {err}");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!("usage: t1scout [healthcheck]");
            ExitCode::from(2)
        }
    }
}

fn run_server() -> ExitCode {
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

    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(err) => {
            tracing::error!(error = %err, "failed to build async runtime");
            return ExitCode::FAILURE;
        }
    };

    runtime.block_on(serve_main(config))
}

async fn serve_main(config: Config) -> ExitCode {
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
    // An invalid RUST_LOG falls back to `info`, with a warning once logging works.
    let (filter, invalid) = match std::env::var("RUST_LOG") {
        Ok(value) => match EnvFilter::try_new(&value) {
            Ok(filter) => (filter, None),
            Err(err) => (EnvFilter::new("info"), Some(err.to_string())),
        },
        Err(std::env::VarError::NotPresent) => (EnvFilter::new("info"), None),
        Err(std::env::VarError::NotUnicode(_)) => {
            (EnvFilter::new("info"), Some("not valid UTF-8".to_owned()))
        }
    };

    tracing_subscriber::fmt().with_env_filter(filter).init();

    if let Some(err) = invalid {
        tracing::warn!(error = %err, "RUST_LOG is invalid; using the default level (info)");
    }
}
