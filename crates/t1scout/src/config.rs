use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;

pub const ENV_BIND_ADDRESS: &str = "T1SCOUT_BIND_ADDRESS";
pub const ENV_PORT: &str = "T1SCOUT_PORT";
pub const ENV_DATA_DIR: &str = "T1SCOUT_DATA_DIR";
pub const ENV_DATABASE_PATH: &str = "T1SCOUT_DATABASE_PATH";
pub const ENV_PEPPER_FILE: &str = "T1SCOUT_PEPPER_FILE";
pub const ENV_ENCRYPTION_KEY_FILE: &str = "T1SCOUT_ENCRYPTION_KEY_FILE";
pub const ENV_JWT_KEY_FILE: &str = "T1SCOUT_JWT_KEY_FILE";

pub const DEFAULT_BIND_ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
pub const DEFAULT_PORT: u16 = 1337;
pub const DEFAULT_DATA_DIR: &str = "data";
/// File name of the database inside the data directory, unless `T1SCOUT_DATABASE_PATH` overrides it.
pub const DATABASE_FILE_NAME: &str = "t1scout.sqlite";

// Settings that will hold secrets (e.g. API_SECRET, key material) must use `hide_env_values = true`,
// have no default shown in help, be read as a plain `String` with no fallible `value_parser` (clap
// errors print the raw value), and be wrapped in `secrecy` and validated after parsing with an error
// that never prints the value.
/// Nightscout-compatible CGM server.
#[derive(Debug, Clone, PartialEq, Eq, clap::Parser)]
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

    /// File with the pepper (HMAC key for stored credentials), e.g. a Docker secret: 32 raw bytes or 64 hex
    /// characters. Never created (default: generated in <T1SCOUT_DATA_DIR>/keys/pepper.key).
    #[arg(
        long = "pepper-file",
        env = ENV_PEPPER_FILE,
        value_name = ENV_PEPPER_FILE,
        value_parser = non_empty_path,
    )]
    pub pepper_file: Option<PathBuf>,

    /// File with the encryption key (AES-256-GCM, for encrypted token copies), e.g. a Docker secret: 32 raw
    /// bytes or 64 hex characters. Never created (default: generated in <T1SCOUT_DATA_DIR>/keys/encryption.key).
    #[arg(
        long = "encryption-key-file",
        env = ENV_ENCRYPTION_KEY_FILE,
        value_name = ENV_ENCRYPTION_KEY_FILE,
        value_parser = non_empty_path,
    )]
    pub encryption_key_file: Option<PathBuf>,

    /// File with the JWT signing key (HS256), e.g. a Docker secret: 32 raw bytes or 64 hex characters.
    /// Never created (default: generated in <T1SCOUT_DATA_DIR>/keys/jwt.key).
    #[arg(
        long = "jwt-key-file",
        env = ENV_JWT_KEY_FILE,
        value_name = ENV_JWT_KEY_FILE,
        value_parser = non_empty_path,
    )]
    pub jwt_key_file: Option<PathBuf>,
}

fn non_empty_path(s: &str) -> Result<PathBuf, String> {
    if s.trim().is_empty() {
        Err("must not be empty".to_owned())
    } else {
        Ok(PathBuf::from(s))
    }
}

impl Config {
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
    use clap::{CommandFactory, Parser};

    use super::*;

    #[test]
    fn defaults_when_no_args_are_passed() {
        // Assumes no T1SCOUT_* variables are set in the test environment.
        let cfg = Config::try_parse_from(["t1scout"]).expect("defaults should parse");
        assert_eq!(cfg.bind_addr, IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert_eq!(cfg.port, 1337);
        assert_eq!(cfg.data_dir, PathBuf::from("data"));
        assert_eq!(cfg.database_path(), PathBuf::from("data/t1scout.sqlite"));
        assert_eq!(
            cfg.socket_addr(),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 1337)
        );
    }

    #[test]
    fn overrides_all_four_settings() {
        let cfg = Config::try_parse_from([
            "t1scout",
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
        let cfg = Config::try_parse_from(["t1scout", "--bind-address", "::1"])
            .expect("IPv6 bind address should parse");
        assert_eq!(cfg.bind_addr, IpAddr::V6(Ipv6Addr::LOCALHOST));
    }

    #[test]
    fn rejects_invalid_bind_address() {
        let err = Config::try_parse_from(["t1scout", "--bind-address", "not-an-ip"])
            .expect_err("invalid IP should fail");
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
            let err =
                Config::try_parse_from(["t1scout", arg]).expect_err("invalid port should fail");
            assert_eq!(err.kind(), ErrorKind::ValueValidation, "for {arg}");
            let msg = err.to_string();
            assert!(msg.contains(ENV_PORT), "error should name var: {msg}");
        }
    }

    #[test]
    fn rejects_empty_data_dir() {
        for bad in ["", "   "] {
            let err = Config::try_parse_from(["t1scout", "--data-dir", bad])
                .expect_err("empty data dir should fail");
            assert_eq!(err.kind(), ErrorKind::ValueValidation);
            let msg = err.to_string();
            assert!(msg.contains(ENV_DATA_DIR), "error should name var: {msg}");
        }
    }

    #[test]
    fn rejects_empty_database_path() {
        for bad in ["", "   "] {
            let err = Config::try_parse_from(["t1scout", "--database-path", bad])
                .expect_err("empty database path should fail");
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
        let cfg = Config::try_parse_from(["t1scout", "--data-dir", "/var/lib/t1scout"])
            .expect("data dir should parse");
        assert_eq!(cfg.data_dir, PathBuf::from("/var/lib/t1scout"));
        assert_eq!(
            cfg.database_path(),
            PathBuf::from("/var/lib/t1scout/t1scout.sqlite")
        );
    }

    #[test]
    fn database_path_override_wins_over_data_dir() {
        let cfg = Config::try_parse_from([
            "t1scout",
            "--data-dir",
            "/var/lib/t1scout",
            "--database-path",
            "/srv/db/t1scout.sqlite",
        ])
        .expect("override should parse");
        assert_eq!(cfg.data_dir, PathBuf::from("/var/lib/t1scout"));
        assert_eq!(cfg.database_path(), PathBuf::from("/srv/db/t1scout.sqlite"));
    }

    const KEY_FILE_SETTINGS: [(&str, &str, &str); 3] = [
        ("--pepper-file", "pepper_file", ENV_PEPPER_FILE),
        (
            "--encryption-key-file",
            "encryption_key_file",
            ENV_ENCRYPTION_KEY_FILE,
        ),
        ("--jwt-key-file", "jwt_key_file", ENV_JWT_KEY_FILE),
    ];

    #[test]
    fn key_files_default_to_none() {
        let cfg = Config::try_parse_from(["t1scout"]).expect("defaults should parse");
        assert_eq!(cfg.pepper_file, None);
        assert_eq!(cfg.encryption_key_file, None);
        assert_eq!(cfg.jwt_key_file, None);
    }

    #[test]
    fn key_file_flags_parse() {
        let cfg = Config::try_parse_from([
            "t1scout",
            "--pepper-file",
            "/run/secrets/pepper",
            "--encryption-key-file",
            "/run/secrets/encryption",
            "--jwt-key-file",
            "/run/secrets/jwt",
        ])
        .expect("key file flags should parse");
        assert_eq!(cfg.pepper_file, Some(PathBuf::from("/run/secrets/pepper")));
        assert_eq!(
            cfg.encryption_key_file,
            Some(PathBuf::from("/run/secrets/encryption"))
        );
        assert_eq!(cfg.jwt_key_file, Some(PathBuf::from("/run/secrets/jwt")));
    }

    #[test]
    fn key_file_settings_read_their_env_vars() {
        // Setting variables in-process needs `unsafe`; the binary tests set them for real.
        let command = Config::command();
        for (_, id, var) in KEY_FILE_SETTINGS {
            let arg = command
                .get_arguments()
                .find(|arg| arg.get_id() == id)
                .expect("argument should exist");
            assert_eq!(
                arg.get_env().and_then(|env| env.to_str()),
                Some(var),
                "for {id}"
            );
        }
    }

    #[test]
    fn rejects_empty_key_file_paths() {
        for (flag, _, var) in KEY_FILE_SETTINGS {
            for bad in ["", "   "] {
                let err = Config::try_parse_from(["t1scout", flag, bad])
                    .expect_err("empty key file path should fail");
                assert_eq!(err.kind(), ErrorKind::ValueValidation, "for {flag}");
                let msg = err.to_string();
                assert!(msg.contains(var), "error should name {var}: {msg}");
            }
        }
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
            ENV_PEPPER_FILE,
            ENV_ENCRYPTION_KEY_FILE,
            ENV_JWT_KEY_FILE,
        ] {
            let expected = format!("[env: {var}");
            assert!(
                help.contains(&expected),
                "long help should contain {expected:?}:\n{help}"
            );
        }
    }
}
