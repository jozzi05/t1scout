//! Key material kept outside the database: the pepper (HMAC-SHA256 key for keyed credential hashes, auth spec
//! D2), the AES-256-GCM key for encrypted token copies (D3) and the HS256 JWT signing key. Each is 32 bytes and
//! independent of the others, so each can be rotated on its own.
//!
//! - **Source:** the environment only (`T1SCOUT_PEPPER`, `T1SCOUT_ENCRYPTION_KEY`, `T1SCOUT_JWT_KEY`); a value on
//!   the command line is refused by `Config::load`. Nothing is generated or written: the operator creates each
//!   key with `openssl rand -hex 32`.
//! - **Format:** exactly 64 hex characters, either case, nothing else (no whitespace, no newline). An empty value
//!   counts as missing. No two keys may be equal.
//! - **Rotation:** changing a key invalidates what it protects (JWTs, stored hashes, encrypted copies); see
//!   docs/deploy/docker.md.
//! - **Exposure:** key bytes never appear in logs, errors or `Debug` output, and errors name variables only. The
//!   environment itself stays readable via `/proc/<pid>/environ` and `docker inspect`; it is not cleared with
//!   `remove_var`, which is unsafe once threads run.
//! - **Audit:** a key failure is a startup error, nothing to audit; #161 audits key events once keys can change
//!   at runtime.

use secrecy::{ExposeSecret, ExposeSecretMut, SecretBox, SecretString};

/// Length of every key in bytes.
pub const KEY_LEN: usize = 32;

pub const ENV_PEPPER: &str = "T1SCOUT_PEPPER";
pub const ENV_ENCRYPTION_KEY: &str = "T1SCOUT_ENCRYPTION_KEY";
pub const ENV_JWT_KEY: &str = "T1SCOUT_JWT_KEY";

const GENERATE: &str = "`openssl rand -hex 32`";

/// One 32-byte key. Wiped from memory on drop; `Debug` never shows the bytes.
pub struct Key(SecretBox<[u8; KEY_LEN]>);

impl ExposeSecret<[u8; KEY_LEN]> for Key {
    fn expose_secret(&self) -> &[u8; KEY_LEN] {
        self.0.expose_secret()
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(<redacted>)")
    }
}

/// The installation's key material.
#[derive(Debug)]
pub struct Keys {
    pepper: Key,
    encryption: Key,
    jwt: Key,
}

/// A key setting as read from the environment, before validation. `Debug` is redacted.
#[derive(Clone, Debug)]
pub enum KeyInput {
    Text(SecretString),
    /// The value is not valid UTF-8; its bytes are not kept.
    NotUtf8,
}

/// The three key settings, moved out of the configuration.
#[derive(Debug, Default)]
pub struct KeySources {
    pub pepper: Option<KeyInput>,
    pub encryption: Option<KeyInput>,
    pub jwt: Option<KeyInput>,
}

#[derive(Debug, thiserror::Error)]
pub enum KeyError {
    #[error("{}", invalid_message(missing, malformed))]
    Invalid {
        missing: Vec<&'static str>,
        malformed: Vec<&'static str>,
    },
    #[error("{first} and {second} hold the same key; generate each key separately with {GENERATE}")]
    Duplicate {
        first: &'static str,
        second: &'static str,
    },
}

fn invalid_message(missing: &[&str], malformed: &[&str]) -> String {
    let mut parts = Vec::new();
    if !missing.is_empty() {
        parts.push(format!("missing {}", missing.join(", ")));
    }
    if !malformed.is_empty() {
        parts.push(format!(
            "malformed {} (must be {} hex characters)",
            malformed.join(", "),
            2 * KEY_LEN
        ));
    }
    parts.push(format!("generate each key with {GENERATE}"));
    parts.join("; ")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Pepper,
    Encryption,
    Jwt,
}

impl Kind {
    const ALL: [Self; 3] = [Self::Pepper, Self::Encryption, Self::Jwt];

    fn env_var(self) -> &'static str {
        match self {
            Self::Pepper => ENV_PEPPER,
            Self::Encryption => ENV_ENCRYPTION_KEY,
            Self::Jwt => ENV_JWT_KEY,
        }
    }
}

enum Problem {
    Missing,
    Malformed,
}

impl Keys {
    /// Validate and decode the three keys. Reports every missing and malformed key at once, then refuses equal
    /// keys. Pure: reads no environment and does no I/O.
    pub fn load(sources: KeySources) -> Result<Self, KeyError> {
        let KeySources {
            pepper,
            encryption,
            jwt,
        } = sources;
        let mut missing = Vec::new();
        let mut malformed = Vec::new();
        let mut check = |kind: Kind, input| match decode(input) {
            Ok(key) => Some(key),
            Err(Problem::Missing) => {
                missing.push(kind.env_var());
                None
            }
            Err(Problem::Malformed) => {
                malformed.push(kind.env_var());
                None
            }
        };
        // In `Kind::ALL` order, so the report lists the variables in a fixed order.
        let pepper = check(Kind::Pepper, pepper);
        let encryption = check(Kind::Encryption, encryption);
        let jwt = check(Kind::Jwt, jwt);
        let (Some(pepper), Some(encryption), Some(jwt)) = (pepper, encryption, jwt) else {
            return Err(KeyError::Invalid { missing, malformed });
        };
        let keys = Self {
            pepper,
            encryption,
            jwt,
        };
        keys.check_distinct()?;
        Ok(keys)
    }

    /// HMAC-SHA256 key for keyed credential hashes (D2).
    pub fn pepper(&self) -> &Key {
        &self.pepper
    }

    /// AES-256-GCM key for the encrypted copy of v2 tokens (D3).
    pub fn encryption(&self) -> &Key {
        &self.encryption
    }

    /// HS256 JWT signing key.
    pub fn jwt(&self) -> &Key {
        &self.jwt
    }

    fn get(&self, kind: Kind) -> &Key {
        match kind {
            Kind::Pepper => &self.pepper,
            Kind::Encryption => &self.encryption,
            Kind::Jwt => &self.jwt,
        }
    }

    /// Plain `==`: a one-off startup comparison of operator-supplied values, with no timing an attacker sees.
    fn check_distinct(&self) -> Result<(), KeyError> {
        for (i, &first) in Kind::ALL.iter().enumerate() {
            for &second in Kind::ALL.iter().skip(i + 1) {
                if self.get(first).expose_secret() == self.get(second).expose_secret() {
                    return Err(KeyError::Duplicate {
                        first: first.env_var(),
                        second: second.env_var(),
                    });
                }
            }
        }
        Ok(())
    }
}

/// `None` or empty is missing; anything but exactly 64 hex characters is malformed.
fn decode(input: Option<KeyInput>) -> Result<Key, Problem> {
    let text = match input {
        None => return Err(Problem::Missing),
        Some(KeyInput::NotUtf8) => return Err(Problem::Malformed),
        Some(KeyInput::Text(text)) => text,
    };
    let hex = text.expose_secret().as_bytes();
    if hex.is_empty() {
        return Err(Problem::Missing);
    }
    if hex.len() != 2 * KEY_LEN {
        return Err(Problem::Malformed);
    }
    let mut secret = SecretBox::<[u8; KEY_LEN]>::default();
    base16ct::mixed::decode(hex, secret.expose_secret_mut()).map_err(|_| Problem::Malformed)?;
    Ok(Key(secret))
}

#[cfg(test)]
mod tests {
    use std::error::Error as _;

    use super::*;

    fn lower_hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Distinct, recognisable key bytes per seed.
    fn sample(seed: u8) -> [u8; KEY_LEN] {
        std::array::from_fn(|i| seed.wrapping_mul(31).wrapping_add(u8::try_from(i).unwrap()))
    }

    fn text(value: &str) -> Option<KeyInput> {
        Some(KeyInput::Text(SecretString::from(value)))
    }

    fn valid_sources() -> KeySources {
        KeySources {
            pepper: text(&lower_hex(&sample(1))),
            encryption: text(&lower_hex(&sample(2))),
            jwt: text(&lower_hex(&sample(3))),
        }
    }

    fn bytes(key: &Key) -> [u8; KEY_LEN] {
        *key.expose_secret()
    }

    fn invalid(err: KeyError) -> (Vec<&'static str>, Vec<&'static str>) {
        match err {
            KeyError::Invalid { missing, malformed } => (missing, malformed),
            KeyError::Duplicate { .. } => panic!("expected Invalid, got {err:?}"),
        }
    }

    fn assert_leaks_nothing(text: &str, secret: &[u8]) {
        let lower = lower_hex(secret);
        assert!(!text.contains(&lower), "lower hex leaked: {text}");
        assert!(
            !text.contains(&lower.to_uppercase()),
            "upper hex leaked: {text}"
        );
        assert!(
            !text.contains(&format!("{secret:?}")),
            "byte list leaked: {text}"
        );
        if let Ok(raw) = std::str::from_utf8(secret) {
            assert!(!text.contains(raw), "raw bytes leaked: {text}");
        }
    }

    /// Display, Debug and every `source()` of `err`.
    fn rendered(err: &KeyError) -> String {
        let mut out = format!("{err} {err:?}");
        let mut source = err.source();
        while let Some(inner) = source {
            out.push_str(&format!(" {inner} {inner:?}"));
            source = inner.source();
        }
        out
    }

    #[test]
    fn valid_keys_load_with_their_bytes() {
        let keys = Keys::load(KeySources {
            pepper: text(&lower_hex(&sample(1))),
            encryption: text(&lower_hex(&sample(2)).to_uppercase()),
            jwt: text("00ff00FF00ff00FF00ff00FF00ff00FF00ff00FF00ff00FF00ff00FF00ff00Ff"),
        })
        .unwrap();
        assert_eq!(bytes(keys.pepper()), sample(1));
        assert_eq!(bytes(keys.encryption()), sample(2));
        let jwt: [u8; KEY_LEN] = std::array::from_fn(|i| if i % 2 == 0 { 0 } else { 0xff });
        assert_eq!(bytes(keys.jwt()), jwt);
    }

    #[test]
    fn missing_keys_name_each_variable_and_the_openssl_command() {
        let err = Keys::load(KeySources::default()).unwrap_err();
        assert_eq!(
            err.to_string(),
            "missing T1SCOUT_PEPPER, T1SCOUT_ENCRYPTION_KEY, T1SCOUT_JWT_KEY; \
             generate each key with `openssl rand -hex 32`"
        );
        let (missing, malformed) = invalid(err);
        assert_eq!(missing, [ENV_PEPPER, ENV_ENCRYPTION_KEY, ENV_JWT_KEY]);
        assert!(malformed.is_empty());
    }

    /// Malformed text inputs: wrong length, non-hex, trailing newline, leading space.
    fn malformed_inputs() -> Vec<String> {
        let hex = lower_hex(&sample(1));
        vec![
            hex[..63].to_owned(),
            format!("{hex}0"),
            "0123456789abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQR".to_owned(),
            format!("{hex}\n"),
            format!(" {}", &hex[..63]),
        ]
    }

    #[test]
    fn malformed_keys_are_refused_naming_the_variable() {
        for value in malformed_inputs() {
            let sources = KeySources {
                jwt: text(&value),
                ..valid_sources()
            };
            let (missing, malformed) = invalid(Keys::load(sources).unwrap_err());
            assert!(missing.is_empty(), "for {value:?}");
            assert_eq!(malformed, [ENV_JWT_KEY], "for {value:?}");
        }
    }

    #[test]
    fn malformed_error_is_identical_for_every_input() {
        let expected = "malformed T1SCOUT_PEPPER (must be 64 hex characters); \
                        generate each key with `openssl rand -hex 32`";
        let assert_identical = |input: KeyInput, value: &str| {
            let err = Keys::load(KeySources {
                pepper: Some(input),
                ..valid_sources()
            })
            .unwrap_err();
            assert_eq!(err.to_string(), expected, "for {value:?}");
            let out = rendered(&err);
            if !value.is_empty() {
                assert!(!out.contains(value.trim()), "value leaked: {out}");
            }
            for seed in 1..=3 {
                assert_leaks_nothing(&out, &sample(seed));
            }
        };
        for value in malformed_inputs() {
            assert_identical(KeyInput::Text(SecretString::from(value.as_str())), &value);
        }
        assert_identical(KeyInput::NotUtf8, "");
    }

    #[test]
    fn missing_and_malformed_are_reported_together() {
        let err = Keys::load(KeySources {
            pepper: None,
            encryption: text("not a key"),
            jwt: None,
        })
        .unwrap_err();
        assert_eq!(
            err.to_string(),
            "missing T1SCOUT_PEPPER, T1SCOUT_JWT_KEY; malformed T1SCOUT_ENCRYPTION_KEY \
             (must be 64 hex characters); generate each key with `openssl rand -hex 32`"
        );
    }

    #[test]
    fn equal_keys_are_refused_naming_both_variables() {
        let same = lower_hex(&sample(7));
        let err = Keys::load(KeySources {
            encryption: text(&same.to_uppercase()),
            jwt: text(&same),
            ..valid_sources()
        })
        .unwrap_err();
        assert!(
            matches!(
                err,
                KeyError::Duplicate {
                    first: ENV_ENCRYPTION_KEY,
                    second: ENV_JWT_KEY
                }
            ),
            "{err:?}"
        );
        assert_eq!(
            err.to_string(),
            "T1SCOUT_ENCRYPTION_KEY and T1SCOUT_JWT_KEY hold the same key; \
             generate each key separately with `openssl rand -hex 32`"
        );
        assert_leaks_nothing(&rendered(&err), &sample(7));
    }

    #[test]
    fn debug_output_contains_no_key_bytes() {
        let sources = valid_sources();
        let sources_debug = format!("{sources:?}");
        let input_debug = format!("{:?}", sources.pepper.clone().unwrap());
        let keys = Keys::load(sources).unwrap();
        let keys_debug = format!("{keys:?}");
        for (seed, key) in [keys.pepper(), keys.encryption(), keys.jwt()]
            .into_iter()
            .enumerate()
        {
            let key_debug = format!("{key:?}");
            assert_eq!(key_debug, "Key(<redacted>)");
            let secret = bytes(key);
            assert_eq!(secret, sample(u8::try_from(seed).unwrap() + 1));
            for text in [&keys_debug, &key_debug, &sources_debug, &input_debug] {
                assert_leaks_nothing(text, &secret);
            }
        }
    }

    #[test]
    fn empty_key_counts_as_missing() {
        let (missing, malformed) = invalid(
            Keys::load(KeySources {
                jwt: text(""),
                ..valid_sources()
            })
            .unwrap_err(),
        );
        assert_eq!(missing, [ENV_JWT_KEY]);
        assert!(malformed.is_empty());
    }

    #[test]
    fn non_utf8_input_counts_as_malformed() {
        let (missing, malformed) = invalid(
            Keys::load(KeySources {
                encryption: Some(KeyInput::NotUtf8),
                ..valid_sources()
            })
            .unwrap_err(),
        );
        assert!(missing.is_empty());
        assert_eq!(malformed, [ENV_ENCRYPTION_KEY]);
    }
}
