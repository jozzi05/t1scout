use std::ffi::{OsStr, OsString};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;

use clap::builder::TypedValueParser;
use clap::error::ErrorKind;
use clap::parser::ValueSource;
use clap::{Arg, Command, CommandFactory, FromArgMatches};
use secrecy::SecretString;

use crate::client_ip::TrustedProxies;
use crate::keys::KeyInput;
pub use crate::keys::{ENV_ENCRYPTION_KEY, ENV_JWT_KEY, ENV_PEPPER};

pub const ENV_BIND_ADDRESS: &str = "T1SCOUT_BIND_ADDRESS";
pub const ENV_PORT: &str = "T1SCOUT_PORT";
pub const ENV_DATA_DIR: &str = "T1SCOUT_DATA_DIR";
pub const ENV_DATABASE_PATH: &str = "T1SCOUT_DATABASE_PATH";
pub const ENV_TRUSTED_PROXIES: &str = "T1SCOUT_TRUSTED_PROXIES";

/// Header-read and idle keep-alive timeout armed by the serve loop.
pub const HEADER_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

pub const DEFAULT_BIND_ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
pub const DEFAULT_PORT: u16 = 1337;
pub const DEFAULT_DATA_DIR: &str = "data";
/// File name of the database inside the data directory, unless `T1SCOUT_DATABASE_PATH` overrides it.
pub const DATABASE_FILE_NAME: &str = "t1scout.sqlite";

/// Arg ids (from the derive) and variables of the key settings, which are read from the environment only.
const KEY_ARGS: [(&str, &str); 3] = [
    ("pepper", ENV_PEPPER),
    ("encryption_key", ENV_ENCRYPTION_KEY),
    ("jwt_key", ENV_JWT_KEY),
];

// Secret settings (the three keys now, API_SECRET later) are read from the environment only; `Config::load`
// refuses a value given on the command line (command lines are visible to other processes). They use
// `hide_env_values = true`, no default, and an infallible value parser straight into a `secrecy` type (clap
// errors print the raw value). They are validated after parsing by their own module, whose error names the
// variable and never the value.
/// Nightscout-compatible CGM server.
#[derive(Debug, Clone, clap::Parser)]
#[command(name = "t1scout", version, about)]
pub struct Config {
    /// Address to bind to.
    #[arg(
        long = "bind-address",
        env = ENV_BIND_ADDRESS,
        value_name = ENV_BIND_ADDRESS,
        default_value_t = DEFAULT_BIND_ADDRESS,
    )]
    pub bind_addr: IpAddr,

    /// TCP port.
    #[arg(
        long,
        env = ENV_PORT,
        value_name = ENV_PORT,
        default_value_t = DEFAULT_PORT,
    )]
    pub port: u16,

    /// Directory for everything the server stores.
    #[arg(
        long,
        env = ENV_DATA_DIR,
        value_name = ENV_DATA_DIR,
        default_value = DEFAULT_DATA_DIR,
        value_parser = non_empty_path,
    )]
    pub data_dir: PathBuf,

    /// SQLite database file (default: <T1SCOUT_DATA_DIR>/t1scout.sqlite).
    #[arg(
        long,
        env = ENV_DATABASE_PATH,
        value_name = ENV_DATABASE_PATH,
        value_parser = non_empty_path,
    )]
    database_path: Option<PathBuf>,

    /// Comma-separated trusted reverse-proxy addresses or CIDRs. Empty means forwarding headers are ignored.
    #[arg(
        long = "trusted-proxies",
        env = ENV_TRUSTED_PROXIES,
        value_name = ENV_TRUSTED_PROXIES,
        default_value = "",
    )]
    pub trusted_proxies: TrustedProxies,

    /// Pepper: HMAC-SHA256 key for stored credentials. Required, 64 hex characters (`openssl rand -hex 32`).
    /// Environment only.
    #[arg(
        long = "pepper",
        env = ENV_PEPPER,
        value_name = ENV_PEPPER,
        hide_env_values = true,
        value_parser = KeyInputParser,
    )]
    pub pepper: Option<KeyInput>,

    /// Encryption key: AES-256-GCM, for encrypted token copies. Required, 64 hex characters
    /// (`openssl rand -hex 32`). Environment only.
    #[arg(
        long = "encryption-key",
        env = ENV_ENCRYPTION_KEY,
        value_name = ENV_ENCRYPTION_KEY,
        hide_env_values = true,
        value_parser = KeyInputParser,
    )]
    pub encryption_key: Option<KeyInput>,

    /// JWT signing key (HS256). Required, 64 hex characters (`openssl rand -hex 32`). Environment only.
    #[arg(
        long = "jwt-key",
        env = ENV_JWT_KEY,
        value_name = ENV_JWT_KEY,
        hide_env_values = true,
        value_parser = KeyInputParser,
    )]
    pub jwt_key: Option<KeyInput>,
}

fn non_empty_path(s: &str) -> Result<PathBuf, String> {
    if s.trim().is_empty() {
        Err("must not be empty".to_owned())
    } else {
        Ok(PathBuf::from(s))
    }
}

/// Infallible, so clap never builds an error holding a key value, and a non-UTF-8 value reaches `Keys::load`,
/// which names the variable (clap's own UTF-8 error names none).
#[derive(Debug, Clone, Copy)]
struct KeyInputParser;

impl TypedValueParser for KeyInputParser {
    type Value = KeyInput;

    fn parse_ref(
        &self,
        _: &Command,
        _: Option<&Arg>,
        value: &OsStr,
    ) -> Result<KeyInput, clap::Error> {
        Ok(match value.to_str() {
            Some(text) => KeyInput::Text(SecretString::from(text)),
            None => KeyInput::NotUtf8,
        })
    }
}

impl Config {
    /// Parse the process arguments and environment. Use this, not `Config::parse`: it refuses key values given
    /// on the command line.
    pub fn load() -> Result<Self, clap::Error> {
        Self::load_with(Self::command(), std::env::args_os())
    }

    pub(crate) fn load_with<I, T>(mut cmd: Command, args: I) -> Result<Self, clap::Error>
    where
        I: IntoIterator<Item = T>,
        T: Into<OsString> + Clone,
    {
        let mut matches = cmd.try_get_matches_from_mut(args)?;
        for (id, var) in KEY_ARGS {
            if matches.value_source(id) == Some(ValueSource::CommandLine) {
                drop(matches);
                return Err(cmd.error(
                    ErrorKind::ArgumentConflict,
                    format!(
                        "set {var} in the environment, not on the command line \
                         (command lines are visible to other processes)"
                    ),
                ));
            }
        }
        // Moves the typed values out instead of cloning them; the raw values go with `matches` right away.
        let config = Self::from_arg_matches_mut(&mut matches).map_err(|err| err.format(&mut cmd));
        drop(matches);
        config
    }

    pub fn database_path(&self) -> PathBuf {
        self.database_path
            .clone()
            .unwrap_or_else(|| self.data_dir.join(DATABASE_FILE_NAME))
    }

    pub fn socket_addr(&self) -> SocketAddr {
        SocketAddr::new(self.bind_addr, self.port)
    }
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, Ipv6Addr};

    use clap::error::ErrorKind;

    use super::*;

    const HEX: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    /// `Config::command()` with every `env` removed, so no test depends on the process environment.
    fn command_without_env() -> Command {
        let mut cmd = Config::command();
        let ids: Vec<_> = cmd
            .get_arguments()
            .filter(|arg| arg.get_env().is_some())
            .map(|arg| arg.get_id().clone())
            .collect();
        for id in ids {
            cmd = cmd.mut_arg(id, |arg| arg.env(None::<&'static str>));
        }
        cmd
    }

    fn parse(args: &[&str]) -> Result<Config, clap::Error> {
        Config::load_with(
            command_without_env(),
            std::iter::once("t1scout").chain(args.iter().copied()),
        )
    }

    #[test]
    fn defaults_when_no_args_are_passed() {
        let cfg = parse(&[]).expect("defaults should parse");
        assert_eq!(cfg.bind_addr, IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert_eq!(cfg.port, 1337);
        assert_eq!(cfg.data_dir, PathBuf::from("data"));
        assert_eq!(cfg.database_path(), PathBuf::from("data/t1scout.sqlite"));
        assert!(cfg.trusted_proxies.is_empty());
        assert_eq!(HEADER_READ_TIMEOUT, std::time::Duration::from_secs(10));
        assert_eq!(
            cfg.socket_addr(),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 1337)
        );
    }

    #[test]
    fn overrides_all_four_settings() {
        let cfg = parse(&[
            "--bind-address",
            "0.0.0.0",
            "--port",
            "8080",
            "--data-dir",
            "/var/lib/t1scout",
            "--database-path",
            "/srv/db/t1scout.sqlite",
        ])
        .expect("overrides should parse");

        assert_eq!(cfg.bind_addr, IpAddr::V4(Ipv4Addr::UNSPECIFIED));
        assert_eq!(cfg.port, 8080);
        assert_eq!(cfg.data_dir, PathBuf::from("/var/lib/t1scout"));
        assert_eq!(cfg.database_path(), PathBuf::from("/srv/db/t1scout.sqlite"));
        assert_eq!(
            cfg.socket_addr(),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 8080)
        );
    }

    #[test]
    fn supports_ipv6_bind_address() {
        let cfg = parse(&["--bind-address", "::1"]).expect("IPv6 bind address should parse");
        assert_eq!(cfg.bind_addr, IpAddr::V6(Ipv6Addr::LOCALHOST));
    }

    #[test]
    fn rejects_invalid_bind_address() {
        let err = parse(&["--bind-address", "not-an-ip"]).expect_err("invalid IP should fail");
        assert_eq!(err.kind(), ErrorKind::ValueValidation);
        let msg = err.to_string();
        assert!(
            msg.contains(ENV_BIND_ADDRESS),
            "error should name var: {msg}"
        );
        assert!(
            msg.contains("not-an-ip"),
            "error should include bad value: {msg}"
        );
    }

    #[test]
    fn rejects_invalid_port() {
        for arg in [
            "--port=abc",
            "--port=-1",
            "--port=65536",
            "--port=70000",
            "--port=",
        ] {
            let err = parse(&[arg]).expect_err("invalid port should fail");
            assert_eq!(err.kind(), ErrorKind::ValueValidation, "for {arg}");
            let msg = err.to_string();
            assert!(msg.contains(ENV_PORT), "error should name var: {msg}");
        }
    }

    #[test]
    fn rejects_empty_data_dir() {
        for bad in ["", "   "] {
            let err = parse(&["--data-dir", bad]).expect_err("empty data dir should fail");
            assert_eq!(err.kind(), ErrorKind::ValueValidation);
            let msg = err.to_string();
            assert!(msg.contains(ENV_DATA_DIR), "error should name var: {msg}");
        }
    }

    #[test]
    fn rejects_empty_database_path() {
        for bad in ["", "   "] {
            let err =
                parse(&["--database-path", bad]).expect_err("empty database path should fail");
            assert_eq!(err.kind(), ErrorKind::ValueValidation);
            let msg = err.to_string();
            assert!(
                msg.contains(ENV_DATABASE_PATH),
                "error should name var: {msg}"
            );
        }
    }

    #[test]
    fn database_path_follows_data_dir() {
        let cfg = parse(&["--data-dir", "/var/lib/t1scout"]).expect("data dir should parse");
        assert_eq!(cfg.data_dir, PathBuf::from("/var/lib/t1scout"));
        assert_eq!(
            cfg.database_path(),
            PathBuf::from("/var/lib/t1scout/t1scout.sqlite")
        );
    }

    #[test]
    fn database_path_override_wins_over_data_dir() {
        let cfg = parse(&[
            "--data-dir",
            "/var/lib/t1scout",
            "--database-path",
            "/srv/db/t1scout.sqlite",
        ])
        .expect("override should parse");
        assert_eq!(cfg.data_dir, PathBuf::from("/var/lib/t1scout"));
        assert_eq!(cfg.database_path(), PathBuf::from("/srv/db/t1scout.sqlite"));
    }

    const KEY_FLAGS: [(&str, &str); 3] = [
        ("--pepper", ENV_PEPPER),
        ("--encryption-key", ENV_ENCRYPTION_KEY),
        ("--jwt-key", ENV_JWT_KEY),
    ];

    #[test]
    fn key_settings_default_to_none() {
        let cfg = parse(&[]).expect("defaults should parse");
        assert!(cfg.pepper.is_none());
        assert!(cfg.encryption_key.is_none());
        assert!(cfg.jwt_key.is_none());
    }

    #[test]
    fn key_settings_read_their_env_vars_and_hide_values() {
        // Setting variables in-process needs `unsafe`; the binary tests set them for real.
        let command = Config::command();
        for (id, var) in KEY_ARGS {
            let arg = command
                .get_arguments()
                .find(|arg| arg.get_id() == id)
                .expect("argument should exist");
            assert_eq!(
                arg.get_env().and_then(|env| env.to_str()),
                Some(var),
                "for {id}"
            );
            assert!(arg.is_hide_env_values_set(), "for {id}");
        }
    }

    #[test]
    fn key_on_the_command_line_is_rejected_without_echoing_it() {
        for (flag, var) in KEY_FLAGS {
            let joined = format!("{flag}={HEX}");
            for args in [vec![flag, HEX], vec![joined.as_str()]] {
                let err = parse(&args).expect_err("a key on the command line should fail");
                assert_eq!(err.kind(), ErrorKind::ArgumentConflict, "for {args:?}");
                let msg = err.render().to_string();
                assert!(msg.contains(var), "error should name {var}: {msg}");
                assert!(!msg.contains(HEX), "error should not echo the key: {msg}");
            }
        }
    }

    #[test]
    fn config_debug_redacts_keys() {
        let mut cfg = parse(&[]).expect("defaults should parse");
        cfg.pepper = Some(KeyInput::Text(SecretString::from(HEX)));
        cfg.encryption_key = Some(KeyInput::Text(SecretString::from(HEX)));
        cfg.jwt_key = Some(KeyInput::NotUtf8);
        let debug = format!("{cfg:?}");
        assert!(!debug.contains(HEX), "Debug should redact keys: {debug}");
        assert!(!debug.contains(&HEX[..16]), "Debug leaks a prefix: {debug}");
    }

    #[test]
    fn trusted_proxies_accept_plain_ip_and_cidr() {
        let cfg = parse(&["--trusted-proxies", "192.0.2.10,192.0.2.0/24"]).expect("parse");
        assert!(
            cfg.trusted_proxies
                .contains("192.0.2.10".parse().expect("addr"))
        );
        assert!(
            cfg.trusted_proxies
                .contains("192.0.2.200".parse().expect("addr"))
        );
    }

    #[test]
    fn trusted_proxies_reject_invalid_token() {
        let msg = parse(&["--trusted-proxies", "not-a-cidr"])
            .expect_err("invalid")
            .to_string();
        assert!(msg.contains(ENV_TRUSTED_PROXIES), "{msg}");
        assert!(msg.contains("not-a-cidr"), "{msg}");
    }

    #[test]
    fn clap_command_is_valid() {
        Config::command().debug_assert();
    }

    #[test]
    fn long_help_lists_all_env_vars() {
        let help = Config::command().render_long_help().to_string();
        for var in [
            ENV_BIND_ADDRESS,
            ENV_PORT,
            ENV_DATA_DIR,
            ENV_DATABASE_PATH,
            ENV_TRUSTED_PROXIES,
            ENV_PEPPER,
            ENV_ENCRYPTION_KEY,
            ENV_JWT_KEY,
        ] {
            assert!(
                help.contains(&format!("[env: {var}")),
                "long help should contain [env: {var}:\n{help}"
            );
        }
    }
}
