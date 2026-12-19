use std::env::VarError;
use std::net::{AddrParseError, IpAddr, Ipv4Addr, SocketAddr};
use std::num::ParseIntError;
use std::path::PathBuf;

pub const ENV_BIND_ADDRESS: &str = "T1SCOUT_BIND_ADDRESS";
pub const ENV_PORT: &str = "T1SCOUT_PORT";
pub const ENV_DATA_DIR: &str = "T1SCOUT_DATA_DIR";
pub const ENV_DATABASE_PATH: &str = "T1SCOUT_DATABASE_PATH";

pub const DEFAULT_BIND_ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
pub const DEFAULT_PORT: u16 = 1337;
pub const DEFAULT_DATA_DIR: &str = "data";
/// File name of the database inside the data directory, unless `T1SCOUT_DATABASE_PATH` overrides it.
pub const DATABASE_FILE_NAME: &str = "t1scout.sqlite";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub bind_addr: IpAddr,
    pub port: u16,
    /// Directory for everything the server stores (database; later keys in a subdirectory).
    pub data_dir: PathBuf,
    pub database_path: PathBuf,
}

impl Default for Config {
    fn default() -> Self {
        let data_dir = PathBuf::from(DEFAULT_DATA_DIR);
        Self {
            bind_addr: DEFAULT_BIND_ADDRESS,
            port: DEFAULT_PORT,
            database_path: data_dir.join(DATABASE_FILE_NAME),
            data_dir,
        }
    }
}

/// Configuration errors. Parse errors are kept as `reason` (shown in the message, not exposed as `source()`),
/// so error-chain reporters don't print them twice; use the same convention in every error enum. Messages name the variable and may include the offending value: fine for these
/// settings, but variables that carry secrets (e.g. API_SECRET, key paths' contents) must never echo it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("environment variable {var} is not valid UTF-8")]
    NotUnicode { var: &'static str },
    #[error("invalid IP address in {var}={value:?}: {reason}")]
    InvalidBindAddress {
        var: &'static str,
        value: String,
        reason: AddrParseError,
    },
    #[error("invalid port in {var}={value:?} (expected integer 0..=65535): {reason}")]
    InvalidPort {
        var: &'static str,
        value: String,
        reason: ParseIntError,
    },
    #[error("environment variable {var} must not be empty")]
    EmptyPath { var: &'static str },
}

/// Read one variable: `Ok(None)` when unset, `Ok(Some(parsed))` when set and valid.
fn var<T>(
    lookup: &impl Fn(&str) -> Result<String, VarError>,
    name: &'static str,
    parse: impl FnOnce(String) -> Result<T, ConfigError>,
) -> Result<Option<T>, ConfigError> {
    match lookup(name) {
        Ok(value) => parse(value).map(Some),
        Err(VarError::NotPresent) => Ok(None),
        Err(VarError::NotUnicode(_)) => Err(ConfigError::NotUnicode { var: name }),
    }
}

fn non_empty_path(name: &'static str) -> impl FnOnce(String) -> Result<PathBuf, ConfigError> {
    move |value| {
        if value.trim().is_empty() {
            Err(ConfigError::EmptyPath { var: name })
        } else {
            Ok(PathBuf::from(value))
        }
    }
}

impl Config {
    /// Load configuration from process environment variables, falling back to defaults.
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|key| std::env::var(key))
    }

    /// Load configuration using a custom lookup function (useful for isolated tests).
    pub fn from_lookup<F>(lookup: F) -> Result<Self, ConfigError>
    where
        F: Fn(&str) -> Result<String, VarError>,
    {
        let bind_addr = var(&lookup, ENV_BIND_ADDRESS, |value| {
            value
                .parse::<IpAddr>()
                .map_err(|reason| ConfigError::InvalidBindAddress {
                    var: ENV_BIND_ADDRESS,
                    value,
                    reason,
                })
        })?
        .unwrap_or(DEFAULT_BIND_ADDRESS);

        let port = var(&lookup, ENV_PORT, |value| {
            value
                .parse::<u16>()
                .map_err(|reason| ConfigError::InvalidPort {
                    var: ENV_PORT,
                    value,
                    reason,
                })
        })?
        .unwrap_or(DEFAULT_PORT);

        let data_dir = var(&lookup, ENV_DATA_DIR, non_empty_path(ENV_DATA_DIR))?
            .unwrap_or_else(|| PathBuf::from(DEFAULT_DATA_DIR));

        let database_path = var(
            &lookup,
            ENV_DATABASE_PATH,
            non_empty_path(ENV_DATABASE_PATH),
        )?
        .unwrap_or_else(|| data_dir.join(DATABASE_FILE_NAME));

        Ok(Self {
            bind_addr,
            port,
            data_dir,
            database_path,
        })
    }

    pub fn socket_addr(&self) -> SocketAddr {
        SocketAddr::new(self.bind_addr, self.port)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::ffi::OsString;
    use std::net::{Ipv4Addr, Ipv6Addr};

    use super::*;

    fn lookup_from(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Result<String, VarError> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        move |key| map.get(key).cloned().ok_or(VarError::NotPresent)
    }

    #[test]
    fn defaults_when_env_is_unset() {
        let cfg = Config::from_lookup(lookup_from(&[])).expect("defaults should parse");
        assert_eq!(cfg, Config::default());
        assert_eq!(cfg.bind_addr, IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert_eq!(cfg.port, 1337);
        assert_eq!(cfg.database_path, PathBuf::from("data/t1scout.sqlite"));
        assert_eq!(
            cfg.socket_addr(),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 1337)
        );
    }

    #[test]
    fn overrides_from_env() {
        let cfg = Config::from_lookup(lookup_from(&[
            (ENV_BIND_ADDRESS, "0.0.0.0"),
            (ENV_PORT, "8080"),
            (ENV_DATABASE_PATH, "/var/lib/t1scout/db.sqlite"),
        ]))
        .expect("overrides should parse");

        assert_eq!(cfg.bind_addr, IpAddr::V4(Ipv4Addr::UNSPECIFIED));
        assert_eq!(cfg.port, 8080);
        assert_eq!(
            cfg.database_path,
            PathBuf::from("/var/lib/t1scout/db.sqlite")
        );
        assert_eq!(
            cfg.socket_addr(),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 8080)
        );
    }

    #[test]
    fn supports_ipv6_bind_address() {
        let cfg = Config::from_lookup(lookup_from(&[(ENV_BIND_ADDRESS, "::1")]))
            .expect("IPv6 bind address should parse");
        assert_eq!(cfg.bind_addr, IpAddr::V6(Ipv6Addr::LOCALHOST));
    }

    #[test]
    fn rejects_invalid_bind_address() {
        let err = Config::from_lookup(lookup_from(&[(ENV_BIND_ADDRESS, "not-an-ip")]))
            .expect_err("invalid IP should fail");
        assert!(matches!(
            err,
            ConfigError::InvalidBindAddress {
                var: ENV_BIND_ADDRESS,
                ..
            }
        ));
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
        for bad in ["abc", "-1", "70000", ""] {
            let err = Config::from_lookup(lookup_from(&[(ENV_PORT, bad)]))
                .expect_err("invalid port should fail");
            assert!(matches!(
                err,
                ConfigError::InvalidPort { var: ENV_PORT, .. }
            ));
            let msg = err.to_string();
            assert!(msg.contains(ENV_PORT), "error should name var: {msg}");
        }
    }

    #[test]
    fn rejects_empty_database_path() {
        for bad in ["", "   "] {
            let err = Config::from_lookup(lookup_from(&[(ENV_DATABASE_PATH, bad)]))
                .expect_err("empty database path should fail");
            assert_eq!(
                err,
                ConfigError::EmptyPath {
                    var: ENV_DATABASE_PATH
                }
            );
            let msg = err.to_string();
            assert!(
                msg.contains(ENV_DATABASE_PATH),
                "error should name var: {msg}"
            );
        }
    }

    #[test]
    fn rejects_non_unicode_values() {
        let err = Config::from_lookup(|key| {
            if key == ENV_PORT {
                Err(VarError::NotUnicode(OsString::from("bad")))
            } else {
                Err(VarError::NotPresent)
            }
        })
        .expect_err("non-unicode value should fail");

        assert_eq!(err, ConfigError::NotUnicode { var: ENV_PORT });
        assert!(err.to_string().contains(ENV_PORT));
    }

    #[test]
    fn database_path_follows_data_dir() {
        let cfg = Config::from_lookup(lookup_from(&[(ENV_DATA_DIR, "/var/lib/t1scout")]))
            .expect("data dir should parse");
        assert_eq!(cfg.data_dir, PathBuf::from("/var/lib/t1scout"));
        assert_eq!(
            cfg.database_path,
            PathBuf::from("/var/lib/t1scout/t1scout.sqlite")
        );
    }

    #[test]
    fn database_path_override_wins_over_data_dir() {
        let cfg = Config::from_lookup(lookup_from(&[
            (ENV_DATA_DIR, "/var/lib/t1scout"),
            (ENV_DATABASE_PATH, "/srv/db/t1scout.sqlite"),
        ]))
        .expect("override should parse");
        assert_eq!(cfg.data_dir, PathBuf::from("/var/lib/t1scout"));
        assert_eq!(cfg.database_path, PathBuf::from("/srv/db/t1scout.sqlite"));
    }

    #[test]
    fn rejects_empty_data_dir() {
        let err = Config::from_lookup(lookup_from(&[(ENV_DATA_DIR, " ")]))
            .expect_err("empty data dir should fail");
        assert_eq!(err, ConfigError::EmptyPath { var: ENV_DATA_DIR });
        assert!(err.to_string().contains(ENV_DATA_DIR));
    }
}
