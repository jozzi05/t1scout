//! Host commands (`t1scout admin …`), run instead of the server with the same settings. They open an existing,
//! fully migrated database ([`crate::store::Store::open_existing`]) and never create or migrate one. Their logs go to
//! stderr (see `main.rs`), so stdout carries only what the command prints for the owner.

mod reset_secret;

use std::io::Write;
use std::process::ExitCode;

use crate::config::{AdminCommand, Command, Config};

/// Run `command` with `config`. Output for the owner goes to `stdout`, messages to `stderr`.
pub async fn run(
    command: Command,
    config: Config,
    stdout: &mut impl Write,
    stderr: &mut impl Write,
) -> ExitCode {
    match command {
        Command::Admin(AdminCommand::ResetSecret) => {
            reset_secret::run(config, stdout, stderr).await
        }
    }
}
