use std::env::VarError;
use std::fmt;
use std::net::{AddrParseError, IpAddr, Ipv4Addr, SocketAddr};
use std::num::ParseIntError;
use std::path::PathBuf;

pub const ENV_BIND_ADDRESS: &str = "T1SCOUT_BIND_ADDRESS";
pub const ENV_PORT: &str = "T1SCOUT_PORT";
pub const ENV_DATABASE_PATH: &str = "T1SCOUT_DATABASE_PATH";

pub const DEFAULT_BIND_ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
pub const DEFAULT_PORT: u16 = 1337;
pub const DEFAULT_DATABASE_PATH: &str = "data/t1scout.sqlite";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub bind_addr: IpAddr,
    pub port: u16,
    pub database_path: PathBuf,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            bind_addr: DEFAULT_BIND_ADDRESS,
            port: DEFAULT_PORT,
            database_path: PathBuf::from(DEFAULT_DATABASE_PATH),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    NotUnicode {
        var: &'static str,
    },
    InvalidBindAddress {
        var: &'static str,
        value: String,
        source: AddrParseError,
    },
    InvalidPort {
        var: &'static str,
        value: String,
        source: ParseIntError,
    },
    EmptyDatabasePath {
        var: &'static str,
    },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotUnicode { var } => {
                write!(f, "environment variable {var} is not valid UTF-8")
            }
            Self::InvalidBindAddress { var, value, source } => {
                write!(f, "invalid IP address in {var}={value:?}: {source}")
            }
            Self::InvalidPort { var, value, source } => {
                write!(
                    f,
                    "invalid port in {var}={value:?} (expected integer 0..=65535): {source}"
                )
            }
            Self::EmptyDatabasePath { var } => {
                write!(f, "environment variable {var} must not be empty")
            }
        }
    }
}

impl std::error::Error for ConfigError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidBindAddress { source, .. } => Some(source),
            Self::InvalidPort { source, .. } => Some(source),
            Self::NotUnicode { .. } | Self::EmptyDatabasePath { .. } => None,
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
        let bind_addr = match lookup(ENV_BIND_ADDRESS) {
            Ok(value) => {
                value
                    .parse::<IpAddr>()
                    .map_err(|source| ConfigError::InvalidBindAddress {
                        var: ENV_BIND_ADDRESS,
                        value,
                        source,
                    })?
            }
            Err(VarError::NotPresent) => DEFAULT_BIND_ADDRESS,
            Err(VarError::NotUnicode(_)) => {
                return Err(ConfigError::NotUnicode {
                    var: ENV_BIND_ADDRESS,
                });
            }
        };

        let port = match lookup(ENV_PORT) {
            Ok(value) => value
                .parse::<u16>()
                .map_err(|source| ConfigError::InvalidPort {
                    var: ENV_PORT,
                    value,
                    source,
                })?,
            Err(VarError::NotPresent) => DEFAULT_PORT,
            Err(VarError::NotUnicode(_)) => {
                return Err(ConfigError::NotUnicode { var: ENV_PORT });
            }
        };

        let database_path = match lookup(ENV_DATABASE_PATH) {
            Ok(value) => {
                if value.trim().is_empty() {
                    return Err(ConfigError::EmptyDatabasePath {
                        var: ENV_DATABASE_PATH,
                    });
                }
                PathBuf::from(value)
            }
            Err(VarError::NotPresent) => PathBuf::from(DEFAULT_DATABASE_PATH),
            Err(VarError::NotUnicode(_)) => {
                return Err(ConfigError::NotUnicode {
                    var: ENV_DATABASE_PATH,
                });
            }
        };

        Ok(Self {
            bind_addr,
            port,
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
                ConfigError::EmptyDatabasePath {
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
}
