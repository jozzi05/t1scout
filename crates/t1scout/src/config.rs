use std::ffi::{OsStr, OsString};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;

use axum_client_ip::ClientIpSource;
use clap::builder::{PossibleValue, PossibleValuesParser, TypedValueParser};
use clap::error::ErrorKind;
use clap::parser::ValueSource;
use clap::{Arg, Command, CommandFactory, FromArgMatches};
use secrecy::SecretString;
use t1scout_nightscout::legacy::{Flag, Switch};

pub use crate::auth::{ENV_API_SECRET, ENV_API_SECRET_FILE};
use crate::keys::KeyInput;
pub use crate::keys::{ENV_ENCRYPTION_KEY, ENV_JWT_KEY, ENV_PEPPER};

pub const ENV_BIND_ADDRESS: &str = "T1SCOUT_BIND_ADDRESS";
pub const ENV_PORT: &str = "T1SCOUT_PORT";
pub const ENV_DATA_DIR: &str = "T1SCOUT_DATA_DIR";
pub const ENV_DATABASE_PATH: &str = "T1SCOUT_DATABASE_PATH";
pub const ENV_CLIENT_IP_SOURCE: &str = "T1SCOUT_CLIENT_IP_SOURCE";
pub const ENV_LEGACY_FLAGS: &str = "T1SCOUT_LEGACY_FLAGS";

pub const DEFAULT_BIND_ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
pub const DEFAULT_PORT: u16 = 1337;
pub const DEFAULT_DATA_DIR: &str = "data";
/// File name of the database inside the data directory, unless `T1SCOUT_DATABASE_PATH` overrides it.
pub const DATABASE_FILE_NAME: &str = "t1scout.sqlite";

/// Arg ids (from the derive) and variables of the secret settings, which are read from the environment only.
const SECRET_ARGS: [(&str, &str); 4] = [
    ("pepper", ENV_PEPPER),
    ("encryption_key", ENV_ENCRYPTION_KEY),
    ("jwt_key", ENV_JWT_KEY),
    ("api_secret", ENV_API_SECRET),
];

// Secret settings (the three keys and API_SECRET) are read from the environment only; `Config::load`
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

    /// Where the client IP comes from: `ConnectInfo` (the TCP peer), or the header your reverse proxy sets,
    /// such as `RightmostXForwardedFor`, only when every request reaches the server through that proxy.
    #[arg(
        long = "client-ip-source",
        env = ENV_CLIENT_IP_SOURCE,
        value_name = ENV_CLIENT_IP_SOURCE,
        default_value = "ConnectInfo",
    )]
    pub client_ip_source: ClientIpSource,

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

    /// Legacy API secret for Nightscout clients, at least 32 characters. Stored (as keyed hashes) on the first
    /// start only; later starts use the stored secret. Environment only; prefer API_SECRET_FILE.
    #[arg(
        long = "api-secret",
        env = ENV_API_SECRET,
        value_name = ENV_API_SECRET,
        hide_env_values = true,
        value_parser = KeyInputParser,
    )]
    pub api_secret: Option<KeyInput>,

    /// File holding the legacy API secret (trimmed), such as a Compose secret. Not together with API_SECRET.
    #[arg(
        long = "api-secret-file",
        env = ENV_API_SECRET_FILE,
        value_name = ENV_API_SECRET_FILE,
        value_parser = non_empty_path,
    )]
    pub api_secret_file: Option<PathBuf>,

    /// Legacy (Nightscout) endpoint flags to serve, comma-separated, e.g. `v1.entries.read,v1.entries.write`.
    /// Each listed flag's group is turned on too. When set, the list is applied at every start: listed flags on,
    /// every other switch back to its default; each change is stored and audited. Unset: stored state is kept.
    /// Empty: every switch back to its default.
    #[arg(
        long = "legacy-flags",
        env = ENV_LEGACY_FLAGS,
        value_name = ENV_LEGACY_FLAGS,
        value_delimiter = ',',
        value_parser = legacy_flag_parser(),
    )]
    legacy_flags: Option<Vec<Option<Flag>>>,
}

/// Endpoint ids from the catalogue, plus a hidden empty value so `T1SCOUT_LEGACY_FLAGS=` and a trailing comma
/// parse (an empty item maps to `None`).
fn legacy_flag_parser() -> impl TypedValueParser<Value = Option<Flag>> {
    let ids = Flag::ALL.map(|flag| PossibleValue::new(flag.info().id));
    PossibleValuesParser::new(ids.into_iter().chain([PossibleValue::new("").hide(true)])).map(
        |id| match Switch::from_id(&id) {
            Some(Switch::Flag(flag)) => Some(flag),
            _ => None,
        },
    )
}

fn non_empty_path(s: &str) -> Result<PathBuf, String> {
    if s.trim().is_empty() {
        Err("must not be empty".to_owned())
    } else {
        Ok(PathBuf::from(s))
    }
}

/// Infallible, so clap never builds an error holding a secret value, and a non-UTF-8 value reaches `Keys::load`
/// or `ApiSecretInput::read`, which name the variable (clap's own UTF-8 error names none).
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
    /// Parse the process arguments and environment. Use this, not `Config::parse`: it refuses secret values given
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
        for (id, var) in SECRET_ARGS {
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

    /// `None`: variable unset, keep stored state. `Some(list)`: the operator's whole list (may be empty).
    pub fn legacy_flags(&self) -> Option<Vec<Flag>> {
        self.legacy_flags
            .as_ref()
            .map(|items| items.iter().flatten().copied().collect())
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use clap::error::ErrorKind;
    use secrecy::ExposeSecret;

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

    // Must stay: the ClientIpSource default is a string that `debug_assert` does not parse,
    // so this is the only check of it.
    #[test]
    fn defaults_when_no_args_are_passed() {
        let cfg = parse(&[]).expect("defaults should parse");
        assert_eq!(cfg.bind_addr, IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert_eq!(cfg.port, 1337);
        assert_eq!(cfg.data_dir, PathBuf::from("data"));
        assert_eq!(cfg.database_path(), PathBuf::from("data/t1scout.sqlite"));
        assert_eq!(cfg.client_ip_source, ClientIpSource::ConnectInfo);
        assert_eq!(
            cfg.socket_addr(),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 1337)
        );
    }

    #[test]
    fn overrides_all_settings() {
        let cfg = parse(&[
            "--bind-address",
            "0.0.0.0",
            "--port",
            "8080",
            "--data-dir",
            "/var/lib/t1scout",
            "--database-path",
            "/srv/db/t1scout.sqlite",
            "--client-ip-source",
            "RightmostXForwardedFor",
        ])
        .expect("overrides should parse");

        assert_eq!(cfg.bind_addr, IpAddr::V4(Ipv4Addr::UNSPECIFIED));
        assert_eq!(cfg.port, 8080);
        assert_eq!(cfg.data_dir, PathBuf::from("/var/lib/t1scout"));
        assert_eq!(cfg.database_path(), PathBuf::from("/srv/db/t1scout.sqlite"));
        assert_eq!(cfg.client_ip_source, ClientIpSource::RightmostXForwardedFor);
        assert_eq!(
            cfg.socket_addr(),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 8080)
        );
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

    const SECRET_FLAGS: [(&str, &str); 4] = [
        ("--pepper", ENV_PEPPER),
        ("--encryption-key", ENV_ENCRYPTION_KEY),
        ("--jwt-key", ENV_JWT_KEY),
        ("--api-secret", ENV_API_SECRET),
    ];

    #[test]
    fn key_settings_default_to_none() {
        let cfg = parse(&[]).expect("defaults should parse");
        assert!(cfg.pepper.is_none());
        assert!(cfg.encryption_key.is_none());
        assert!(cfg.jwt_key.is_none());
        assert!(cfg.api_secret.is_none());
        assert!(cfg.api_secret_file.is_none());
    }

    #[test]
    fn secret_settings_read_their_env_vars_and_hide_values() {
        // Setting variables in-process needs `unsafe`; the binary tests set them for real.
        let command = Config::command();
        for (id, var) in SECRET_ARGS {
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
    fn secret_on_the_command_line_is_rejected_without_echoing_it() {
        for (flag, var) in SECRET_FLAGS {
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
    fn config_debug_redacts_secrets() {
        let mut cfg = parse(&[]).expect("defaults should parse");
        cfg.pepper = Some(KeyInput::Text(SecretString::from(HEX)));
        cfg.encryption_key = Some(KeyInput::Text(SecretString::from(HEX)));
        cfg.jwt_key = Some(KeyInput::NotUtf8);
        cfg.api_secret = Some(KeyInput::Text(SecretString::from(HEX)));
        let debug = format!("{cfg:?}");
        assert!(!debug.contains(HEX), "Debug should redact keys: {debug}");
        assert!(!debug.contains(&HEX[..16]), "Debug leaks a prefix: {debug}");
    }

    #[test]
    fn key_input_parser_keeps_utf8_text() {
        let parsed = KeyInputParser
            .parse_ref(&Config::command(), None, OsStr::new("plain-text"))
            .expect("parser is infallible");
        assert!(matches!(parsed, KeyInput::Text(ref t) if t.expose_secret() == "plain-text"));
    }

    #[cfg(unix)]
    #[test]
    fn key_input_parser_maps_non_utf8_to_not_utf8() {
        use std::os::unix::ffi::OsStringExt;

        let raw = OsString::from_vec(vec![0xff, 0xfe, 0xfd]);
        let parsed = KeyInputParser
            .parse_ref(&Config::command(), None, &raw)
            .expect("parser is infallible");
        assert!(matches!(parsed, KeyInput::NotUtf8));
    }

    #[test]
    fn api_secret_file_is_a_path_allowed_on_the_command_line() {
        let cfg = parse(&["--api-secret-file", "/run/secrets/api_secret"]).expect("path parses");
        assert_eq!(
            cfg.api_secret_file,
            Some(PathBuf::from("/run/secrets/api_secret"))
        );
        let command = Config::command();
        let arg = command
            .get_arguments()
            .find(|arg| arg.get_id() == "api_secret_file")
            .expect("argument should exist");
        assert_eq!(
            arg.get_env().and_then(|env| env.to_str()),
            Some(ENV_API_SECRET_FILE)
        );
        let err = parse(&["--api-secret-file", " "]).expect_err("empty path");
        assert_eq!(err.kind(), ErrorKind::ValueValidation);
        assert!(err.to_string().contains(ENV_API_SECRET_FILE), "{err}");
    }

    #[test]
    fn legacy_flags_default_to_unset() {
        let cfg = parse(&[]).expect("defaults should parse");
        assert_eq!(cfg.legacy_flags(), None);
    }

    #[test]
    fn legacy_flags_parse_a_comma_list() {
        let cfg = parse(&["--legacy-flags", "v1.entries.read,v1.entries.write"]).expect("list");
        assert_eq!(
            cfg.legacy_flags(),
            Some(vec![Flag::V1EntriesRead, Flag::V1EntriesWrite])
        );
    }

    #[test]
    fn legacy_flags_empty_value_is_an_empty_list() {
        let cfg = parse(&["--legacy-flags="]).expect("empty value");
        assert_eq!(cfg.legacy_flags(), Some(vec![]));
        let cfg = parse(&["--legacy-flags", "v1.entries.read,"]).expect("trailing comma");
        assert_eq!(cfg.legacy_flags(), Some(vec![Flag::V1EntriesRead]));
    }

    #[test]
    fn legacy_flags_unknown_id_is_refused_naming_the_variable() {
        let err = parse(&["--legacy-flags", "v1.entry.read"]).expect_err("typo");
        assert_eq!(err.kind(), ErrorKind::InvalidValue);
        let msg = err.render().to_string();
        assert!(msg.contains(ENV_LEGACY_FLAGS), "{msg}");
        assert!(msg.contains("v1.entry.read"), "{msg}");
        let ids: Vec<&str> = Flag::ALL.iter().map(|flag| flag.info().id).collect();
        let expected = format!("[possible values: {}]", ids.join(", "));
        let line = msg
            .lines()
            .find(|line| line.contains("[possible values:"))
            .unwrap_or_else(|| panic!("no possible-values line: {msg}"));
        assert_eq!(line.trim(), expected, "{msg}");
    }

    #[test]
    fn legacy_flags_group_id_is_refused() {
        let err = parse(&["--legacy-flags", "v1"]).expect_err("group id");
        assert_eq!(err.kind(), ErrorKind::InvalidValue);
    }

    #[test]
    fn legacy_flags_read_their_env_var() {
        let command = Config::command();
        let arg = command
            .get_arguments()
            .find(|arg| arg.get_id() == "legacy_flags")
            .expect("argument should exist");
        assert_eq!(
            arg.get_env().and_then(|env| env.to_str()),
            Some(ENV_LEGACY_FLAGS)
        );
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
            ENV_CLIENT_IP_SOURCE,
            ENV_PEPPER,
            ENV_ENCRYPTION_KEY,
            ENV_JWT_KEY,
            ENV_API_SECRET,
            ENV_API_SECRET_FILE,
            ENV_LEGACY_FLAGS,
        ] {
            assert!(
                help.contains(&format!("[env: {var}")),
                "long help should contain [env: {var}:\n{help}"
            );
        }
    }
}
