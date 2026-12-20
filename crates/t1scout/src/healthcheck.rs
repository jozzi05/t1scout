//! Synchronous self-healthcheck (`t1scout healthcheck`) for container images without a shell or `curl`.
//!
//! Connects to the configured server over plain TCP using `std::net::TcpStream` (no async runtime or
//! tracing initialisation) and checks that `GET /healthz` answers `HTTP/1.x 200`.

use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use crate::config::{Config, ConfigError};

/// Overall deadline for a single `t1scout healthcheck` invocation.
///
/// Must stay strictly less than `HEALTHCHECK --timeout=5s` in the root `Dockerfile`, so the process exits
/// cleanly with an error message before Docker kills it.
const HEALTHCHECK_DEADLINE: Duration = Duration::from_secs(3);

/// Maximum number of response bytes read while looking for the HTTP status line (`\r\n`).
const MAX_RESPONSE_BYTES: usize = 1024;

/// Maximum number of Unicode scalar values kept in [`HealthcheckError::BadStatus::line`].
const MAX_STATUS_LINE_CHARS: usize = 64;

const REQUEST: &[u8] = b"GET /healthz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n";

#[derive(Debug, thiserror::Error)]
pub enum HealthcheckError {
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error("cannot healthcheck port 0 (ephemeral port is not known to the healthcheck process)")]
    NoPort,
    #[error("failed to connect to {addr}: {reason}")]
    Connect { addr: SocketAddr, reason: io::Error },
    #[error("healthcheck I/O error: {reason}")]
    Io { reason: io::Error },
    #[error("healthcheck timed out")]
    Timeout,
    #[error("unexpected healthcheck status: {line:?}")]
    BadStatus { line: String },
    #[error("malformed healthcheck response: {reason}")]
    Malformed { reason: &'static str },
}

/// Load configuration from the environment and check `/healthz` within [`HEALTHCHECK_DEADLINE`].
pub fn run() -> Result<(), HealthcheckError> {
    let config = Config::from_env()?;
    check(&config, HEALTHCHECK_DEADLINE)
}

/// Check `GET /healthz` on the server described by `config` within a single overall `deadline`.
pub fn check(config: &Config, deadline: Duration) -> Result<(), HealthcheckError> {
    let addr = target(config)?;
    let start = Instant::now();

    let connect_timeout = remaining(start, deadline)?;
    let mut stream = TcpStream::connect_timeout(&addr, connect_timeout).map_err(|reason| {
        if is_timeout(&reason) {
            HealthcheckError::Timeout
        } else {
            HealthcheckError::Connect { addr, reason }
        }
    })?;

    let write_timeout = remaining(start, deadline)?;
    stream
        .set_write_timeout(Some(write_timeout))
        .map_err(|reason| HealthcheckError::Io { reason })?;
    stream.write_all(REQUEST).map_err(map_io_error)?;

    let mut buf = Vec::with_capacity(MAX_RESPONSE_BYTES);
    let mut chunk = [0u8; 256];
    let status_end = loop {
        if let Some(end) = find_crlf(&buf) {
            break Some(end);
        }
        if buf.len() >= MAX_RESPONSE_BYTES {
            break None;
        }

        let read_timeout = remaining(start, deadline)?;
        stream
            .set_read_timeout(Some(read_timeout))
            .map_err(|reason| HealthcheckError::Io { reason })?;

        let space = MAX_RESPONSE_BYTES.saturating_sub(buf.len());
        let to_read = space.min(chunk.len());
        let Some(slice) = chunk.get_mut(..to_read) else {
            break None;
        };

        match stream.read(slice) {
            Ok(0) => break find_crlf(&buf),
            Ok(n) => {
                if let Some(bytes) = slice.get(..n) {
                    buf.extend_from_slice(bytes);
                }
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(map_io_error(err)),
        }
    };

    if buf.is_empty() {
        return Err(HealthcheckError::Malformed {
            reason: "empty response",
        });
    }

    let Some(end) = status_end else {
        return Err(HealthcheckError::Malformed {
            reason: "status line missing CRLF",
        });
    };

    let line = buf.get(..end).unwrap_or_default();
    parse_status_line(line)
}

/// Resolve the target socket address for the healthcheck.
///
/// Unspecified bind addresses (`0.0.0.0`, `::`) map to loopback of the same address family.
fn target(config: &Config) -> Result<SocketAddr, HealthcheckError> {
    if config.port == 0 {
        return Err(HealthcheckError::NoPort);
    }
    let ip = match config.bind_addr {
        IpAddr::V4(addr) if addr.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(addr) if addr.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        addr => addr,
    };
    Ok(SocketAddr::new(ip, config.port))
}

fn remaining(start: Instant, deadline: Duration) -> Result<Duration, HealthcheckError> {
    let rem = deadline.saturating_sub(start.elapsed());
    if rem.is_zero() {
        Err(HealthcheckError::Timeout)
    } else {
        Ok(rem)
    }
}

fn is_timeout(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
    )
}

fn map_io_error(reason: io::Error) -> HealthcheckError {
    if is_timeout(&reason) {
        HealthcheckError::Timeout
    } else {
        HealthcheckError::Io { reason }
    }
}

fn find_crlf(bytes: &[u8]) -> Option<usize> {
    bytes.windows(2).position(|pair| pair == b"\r\n")
}

/// Parse an `HTTP/1.x SP DDD [SP reason]` status line and require status code `200`.
fn parse_status_line(line: &[u8]) -> Result<(), HealthcheckError> {
    let line_str = std::str::from_utf8(line).map_err(|_| HealthcheckError::Malformed {
        reason: "status line is not valid UTF-8",
    })?;

    let Some(rest) = line_str.strip_prefix("HTTP/1.") else {
        return Err(HealthcheckError::Malformed {
            reason: "expected HTTP/1.x status line",
        });
    };

    let mut bytes = rest.bytes();
    let Some(minor) = bytes.next() else {
        return Err(HealthcheckError::Malformed {
            reason: "missing HTTP minor version",
        });
    };
    if !minor.is_ascii_digit() {
        return Err(HealthcheckError::Malformed {
            reason: "invalid HTTP minor version",
        });
    }

    if bytes.next() != Some(b' ') {
        return Err(HealthcheckError::Malformed {
            reason: "expected space after HTTP version",
        });
    }

    let code_bytes = [bytes.next(), bytes.next(), bytes.next()];
    let [Some(d0), Some(d1), Some(d2)] = code_bytes else {
        return Err(HealthcheckError::Malformed {
            reason: "incomplete HTTP status code",
        });
    };
    if !(d0.is_ascii_digit() && d1.is_ascii_digit() && d2.is_ascii_digit()) {
        return Err(HealthcheckError::Malformed {
            reason: "non-numeric HTTP status code",
        });
    }

    // After the 3-digit status code there must be either end-of-line or a space before the reason phrase.
    if !matches!(bytes.next(), None | Some(b' ')) {
        return Err(HealthcheckError::Malformed {
            reason: "unexpected character after HTTP status code",
        });
    }

    if [d0, d1, d2] == *b"200" {
        Ok(())
    } else {
        Err(HealthcheckError::BadStatus {
            line: truncate_chars(line_str, MAX_STATUS_LINE_CHARS),
        })
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config_with(bind_addr: IpAddr, port: u16) -> Config {
        Config {
            bind_addr,
            port,
            ..Config::default()
        }
    }

    #[test]
    fn target_maps_unspecified_ipv4_to_loopback() {
        let cfg = config_with(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 1337);
        assert_eq!(
            target(&cfg).expect("target should resolve"),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 1337)
        );
    }

    #[test]
    fn target_maps_unspecified_ipv6_to_loopback() {
        let cfg = config_with(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 8080);
        assert_eq!(
            target(&cfg).expect("target should resolve"),
            SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 8080)
        );
    }

    #[test]
    fn target_keeps_explicit_addresses() {
        let v4 = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10));
        assert_eq!(
            target(&config_with(v4, 1337)).expect("explicit v4 should resolve"),
            SocketAddr::new(v4, 1337)
        );

        let v6 = IpAddr::V6(Ipv6Addr::LOCALHOST);
        assert_eq!(
            target(&config_with(v6, 9000)).expect("explicit v6 should resolve"),
            SocketAddr::new(v6, 9000)
        );
    }

    #[test]
    fn target_rejects_port_zero() {
        let cfg = config_with(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
        assert!(matches!(target(&cfg), Err(HealthcheckError::NoPort)));
    }

    #[test]
    fn parse_status_line_accepts_http_1_x_200() {
        assert!(parse_status_line(b"HTTP/1.1 200 OK").is_ok());
        assert!(parse_status_line(b"HTTP/1.0 200 OK").is_ok());
        assert!(parse_status_line(b"HTTP/1.1 200").is_ok());
        assert!(parse_status_line(b"HTTP/1.1 200 ").is_ok());
    }

    #[test]
    fn parse_status_line_rejects_non_200_with_bad_status() {
        let err =
            parse_status_line(b"HTTP/1.1 503 Service Unavailable").expect_err("503 should fail");
        match err {
            HealthcheckError::BadStatus { line } => {
                assert_eq!(line, "HTTP/1.1 503 Service Unavailable");
            }
            other => panic!("expected BadStatus, got {other:?}"),
        }

        let err = parse_status_line(b"HTTP/1.1 404").expect_err("404 should fail");
        assert!(matches!(err, HealthcheckError::BadStatus { .. }));
    }

    #[test]
    fn parse_status_line_rejects_malformed_lines() {
        let cases: &[&[u8]] = &[
            b"",
            b"not http",
            b"HTTP/2 200 OK",
            b"HTTP/1.",
            b"HTTP/1.x 200 OK",
            b"HTTP/1.1\t200 OK",
            b"HTTP/1.1 20",
            b"HTTP/1.1 20a OK",
            b"HTTP/1.1 2000 OK",
            b"HTTP/1.1 200OK",
            b"\xff\xfe",
        ];
        for case in cases {
            let err = parse_status_line(case).expect_err("malformed line should fail");
            assert!(
                matches!(err, HealthcheckError::Malformed { .. }),
                "expected Malformed for {case:?}, got {err:?}"
            );
        }
    }

    #[test]
    fn bad_status_truncates_to_64_chars_and_debug_formats() {
        let long_reason = "x".repeat(120);
        let raw = format!("HTTP/1.1 503 {long_reason}");
        let err = parse_status_line(raw.as_bytes()).expect_err("503 should fail");
        match &err {
            HealthcheckError::BadStatus { line } => {
                assert_eq!(line.chars().count(), MAX_STATUS_LINE_CHARS);
                assert!(line.starts_with("HTTP/1.1 503 "));
            }
            other => panic!("expected BadStatus, got {other:?}"),
        }

        // Control characters are escaped by `{:?}` in the Display impl.
        let control = HealthcheckError::BadStatus {
            line: "HTTP/1.1 500 \nfake".to_owned(),
        };
        let rendered = control.to_string();
        assert!(
            !rendered.contains('\n'),
            "Display must escape newlines: {rendered}"
        );
        assert!(
            rendered.contains("\\n"),
            "Display should use Debug quoting: {rendered}"
        );
    }

    #[test]
    fn truncate_chars_handles_multibyte_utf8() {
        let s = "ą".repeat(100);
        let truncated = truncate_chars(&s, MAX_STATUS_LINE_CHARS);
        assert_eq!(truncated.chars().count(), MAX_STATUS_LINE_CHARS);
    }

    #[test]
    fn config_error_is_transparent() {
        let inner = ConfigError::EmptyPath {
            var: crate::config::ENV_DATA_DIR,
        };
        let inner_msg = inner.to_string();
        let outer = HealthcheckError::from(inner);
        assert_eq!(outer.to_string(), inner_msg);
    }

    #[test]
    fn connect_and_io_errors_include_reason_without_exposing_source() {
        use std::error::Error;

        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 1337);
        let connect = HealthcheckError::Connect {
            addr,
            reason: io::Error::new(io::ErrorKind::ConnectionRefused, "refused"),
        };
        assert!(connect.to_string().contains("refused"));
        assert!(connect.source().is_none());

        let io_err = HealthcheckError::Io {
            reason: io::Error::new(io::ErrorKind::BrokenPipe, "broken pipe"),
        };
        assert!(io_err.to_string().contains("broken pipe"));
        assert!(io_err.source().is_none());
    }
}
