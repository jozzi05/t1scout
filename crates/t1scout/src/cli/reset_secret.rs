//! `t1scout admin reset-secret` (auth spec D2): host recovery for the legacy API secret. Needs the server's keys and
//! data settings; ignores `API_SECRET`/`API_SECRET_FILE`. Prints the new secret once on stdout, everything else on
//! stderr. Exit 1, with the cause on stderr, when the keys, the database or the write fail.

use std::io::Write;
use std::process::ExitCode;

use secrecy::ExposeSecret;
use t1scout_core::clock::Clock;
use t1scout_core::time::EpochMillis;

use crate::auth::{CredentialMac, reset_api_secret};
use crate::config::Config;
use crate::error_chain;
use crate::keys::{KeySources, Keys};
use crate::store::Store;

/// Shown after the secret: the running server keeps the old one until it restarts.
pub(crate) const RESTART_NOTE: &str = "The running server still accepts the old secret until it restarts: \
     restart it now (docker compose restart t1scout), then enter the new secret in every uploader and follower app.";

/// The secret is committed but the owner has not seen it: running the command again is the way out.
const STORED_NOT_SHOWN: &str =
    "the new API secret was stored but could not be shown; run the command again";

pub(super) async fn run(
    mut config: Config,
    stdout: &mut impl Write,
    stderr: &mut impl Write,
) -> ExitCode {
    // Not used by this command: dropped before anything else happens.
    drop(config.api_secret.take());
    config.api_secret_file = None;

    let key_sources = KeySources {
        pepper: config.pepper.take(),
        encryption: config.encryption_key.take(),
        jwt: config.jwt_key.take(),
    };
    let mac = match Keys::load(key_sources)
        .map_err(|err| error_chain(&err))
        .and_then(|keys| CredentialMac::new(keys.pepper()).map_err(|err| error_chain(&err)))
    {
        Ok(mac) => mac,
        Err(detail) => {
            say(stderr, &format!("invalid key settings: {detail}"));
            return ExitCode::FAILURE;
        }
    };

    let store = match Store::open_existing(&config.database_path()).await {
        Ok(store) => store,
        Err(err) => {
            say(stderr, &error_chain(&err));
            return ExitCode::FAILURE;
        }
    };
    let code = reset(&store, &mac, Clock::System.now(), stdout, stderr).await;
    store.close().await;
    code
}

/// The reset on an open store, then the output. The secret is written to `stdout` only after the commit.
pub(super) async fn reset(
    store: &Store,
    mac: &CredentialMac,
    now: EpochMillis,
    stdout: &mut impl Write,
    stderr: &mut impl Write,
) -> ExitCode {
    let secret = match reset_api_secret(store, mac, now).await {
        Ok(secret) => secret,
        Err(err) => {
            say(stderr, &error_chain(&err));
            return ExitCode::FAILURE;
        }
    };
    let shown = writeln!(stdout, "{}", secret.expose_secret()).and_then(|()| stdout.flush());
    drop(secret);
    if shown.is_err() {
        say(stderr, STORED_NOT_SHOWN);
        return ExitCode::FAILURE;
    }
    say(stderr, RESTART_NOTE);
    ExitCode::SUCCESS
}

/// A line on stderr. If stderr itself is gone there is nobody left to tell; the exit code still says it.
fn say(stderr: &mut impl Write, message: &str) {
    if writeln!(stderr, "{message}").is_err() {
        tracing::warn!("cannot write to stderr");
    }
}

#[cfg(test)]
mod tests;
