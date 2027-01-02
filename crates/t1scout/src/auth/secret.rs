//! Legacy API secret (auth spec auth-secret-001…010, D1, D2).
//!
//! - **Source:** `API_SECRET` (used as is; empty counts as missing), else the file named by `API_SECRET_FILE`
//!   (UTF-8, trimmed like JS `trim()`; empty after trimming counts as missing). Both set is a startup error. The
//!   value is a bootstrap value only: it is stored on a start where the database has no secret yet, and afterwards
//!   the database is the source of truth. A later value that differs is ignored and logged.
//! - **Storage:** HMAC-SHA256 tags (key `T1SCOUT_PEPPER`) over the secret's SHA-1 and SHA-512 digests, never the
//!   secret or a plain digest. A new secret needs [`MIN_SECRET_CHARS`] characters.
//! - **Matching:** the SHA-1 hex in any case, or the SHA-512 hex in lower case (Nightscout's rule); the plain
//!   secret is refused. The presented hex is decoded with `base16ct` and its tag compared with
//!   `Mac::verify_slice`, both constant-time; nothing is compared with `==`.
//! - **Exposure:** the secret, its digests and the tags never appear in logs, errors or `Debug` output. Messages
//!   name the variable and the file path only.

use std::path::PathBuf;

use hmac::{Hmac, KeyInit, Mac};
use secrecy::{ExposeSecret, ExposeSecretMut, SecretBox, SecretString};
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};
use t1scout_core::audit::{Actor, AuditContext};
use t1scout_core::auth::{self as core_auth, AccessModelError, ApiSecretTags, TAG_LEN};
use t1scout_core::db::{CommitError, WriteTx};
use t1scout_core::time::EpochMillis;

use super::random::{RandomError, random_lower_hex};
use crate::keys::{Key, KeyInput};
use crate::store::Store;

pub const ENV_API_SECRET: &str = "API_SECRET";
pub const ENV_API_SECRET_FILE: &str = "API_SECRET_FILE";
/// Minimum length, in characters, of a secret stored at bootstrap (ADR 0003, D1).
pub(crate) const MIN_SECRET_CHARS: usize = 32;

pub(super) const SHA1_LEN: usize = 20;
const SHA512_LEN: usize = 64;
pub(super) const SHA1_HEX_LEN: usize = 2 * SHA1_LEN;
const SHA512_HEX_LEN: usize = 2 * SHA512_LEN;

/// Domain labels, so a tag over one digest never verifies as a tag over the other (or over a token: `token.rs`).
pub(super) const LABEL_SHA1: &[u8] = b"t1scout/api-secret/sha1\0";
pub(super) const LABEL_SHA512: &[u8] = b"t1scout/api-secret/sha512\0";

const RECOVERY_DOCS: &str = "docs/deploy/docker.md#changing-or-recovering-the-api-secret";

/// The two API-secret settings, moved out of the configuration. `Debug` is redacted through [`KeyInput`].
#[derive(Debug, Default)]
pub struct ApiSecretSources {
    pub value: Option<KeyInput>,
    pub file: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InputSource {
    Env,
    File,
}

impl InputSource {
    fn var(self) -> &'static str {
        match self {
            Self::Env => ENV_API_SECRET,
            Self::File => ENV_API_SECRET_FILE,
        }
    }
}

/// A non-empty plain secret and the variable it came from. `Debug` prints only the source.
pub struct ApiSecretInput {
    secret: SecretString,
    source: InputSource,
}

impl std::fmt::Debug for ApiSecretInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApiSecretInput")
            .field("source", &self.source)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ApiSecretError {
    #[error("set {ENV_API_SECRET} or {ENV_API_SECRET_FILE}, not both")]
    BothSet,
    #[error("{ENV_API_SECRET} is not valid UTF-8")]
    NotUtf8,
    #[error("cannot read {ENV_API_SECRET_FILE} '{}'", path.display())]
    ReadFile {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{ENV_API_SECRET_FILE} '{}' is not valid UTF-8", path.display())]
    FileNotUtf8 { path: PathBuf },
    #[error("{var} must be at least {MIN_SECRET_CHARS} characters for a new API secret")]
    TooShort { var: &'static str },
    #[error("T1SCOUT_PEPPER cannot key HMAC-SHA256")]
    Pepper,
    #[error("cannot load or store the API secret")]
    Storage(#[source] AccessModelError),
}

impl ApiSecretInput {
    /// Reads the secret before the database opens. No length check here: a short value only matters when nothing
    /// is stored yet ([`bootstrap_api_secret`]).
    pub async fn read(sources: ApiSecretSources) -> Result<Option<Self>, ApiSecretError> {
        let ApiSecretSources { value, file } = sources;
        let value = match value {
            Some(KeyInput::Text(text)) if text.expose_secret().is_empty() => None,
            other => other,
        };
        match (value, file) {
            (Some(_), Some(_)) => Err(ApiSecretError::BothSet),
            (Some(KeyInput::NotUtf8), None) => Err(ApiSecretError::NotUtf8),
            (Some(KeyInput::Text(secret)), None) => Ok(Some(Self {
                secret,
                source: InputSource::Env,
            })),
            (None, Some(path)) => Self::read_file(path).await,
            (None, None) => Ok(None),
        }
    }

    async fn read_file(path: PathBuf) -> Result<Option<Self>, ApiSecretError> {
        let contents = match tokio::fs::read_to_string(&path).await {
            Ok(text) => SecretString::from(text),
            Err(err) if err.kind() == std::io::ErrorKind::InvalidData => {
                return Err(ApiSecretError::FileNotUtf8 { path });
            }
            Err(source) => return Err(ApiSecretError::ReadFile { path, source }),
        };
        // JS `trim()` also strips U+FEFF (a BOM from Windows editors); std's whitespace does not include it.
        let trimmed = contents
            .expose_secret()
            .trim_matches(|c: char| c.is_whitespace() || c == '\u{FEFF}');
        if trimmed.is_empty() {
            return Ok(None);
        }
        Ok(Some(Self {
            secret: SecretString::from(trimmed),
            source: InputSource::File,
        }))
    }
}

/// HMAC-SHA256 keyed with the pepper. One per process, shared by every stored-credential check (D2).
pub struct CredentialMac(Hmac<Sha256>);

impl std::fmt::Debug for CredentialMac {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("CredentialMac").field(&"[REDACTED]").finish()
    }
}

impl CredentialMac {
    pub fn new(pepper: &Key) -> Result<Self, ApiSecretError> {
        Hmac::<Sha256>::new_from_slice(pepper.expose_secret())
            .map(Self)
            .map_err(|_| ApiSecretError::Pepper)
    }

    pub(crate) fn tag(&self, label: &[u8], data: &[u8]) -> [u8; TAG_LEN] {
        self.0
            .clone()
            .chain_update(label)
            .chain_update(data)
            .finalize()
            .into_bytes()
            .into()
    }

    /// Constant-time (`verify_slice`).
    pub(crate) fn verify(&self, label: &[u8], data: &[u8], tag: &[u8; TAG_LEN]) -> bool {
        self.0
            .clone()
            .chain_update(label)
            .chain_update(data)
            .verify_slice(tag)
            .is_ok()
    }
}

/// Result of the startup bootstrap: the stored tags, if a secret is set. `Debug` prints no bytes.
pub struct ApiSecretState(Option<ApiSecretTags>);

impl std::fmt::Debug for ApiSecretState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApiSecretState")
            .field("set", &self.is_set())
            .finish()
    }
}

impl ApiSecretState {
    pub(crate) fn is_set(&self) -> bool {
        self.0.is_some()
    }

    pub(crate) fn into_tags(self) -> Option<ApiSecretTags> {
        self.0
    }

    /// No secret, without touching a database.
    #[cfg(test)]
    pub(crate) fn none() -> Self {
        Self(None)
    }
}

/// SHA-1 and SHA-512 of the secret's UTF-8 bytes (Nightscout `genHash`), in zeroizing boxes.
struct Digests {
    sha1: SecretBox<[u8; SHA1_LEN]>,
    sha512: SecretBox<[u8; SHA512_LEN]>,
}

fn digests(secret: &SecretString) -> Digests {
    let bytes = secret.expose_secret().as_bytes();
    let mut sha1 = SecretBox::<[u8; SHA1_LEN]>::default();
    Sha1::new()
        .chain_update(bytes)
        .finalize_into(sha1.expose_secret_mut().into());
    let mut sha512 = SecretBox::new(Box::new([0; SHA512_LEN]));
    Sha512::new()
        .chain_update(bytes)
        .finalize_into(sha512.expose_secret_mut().into());
    Digests { sha1, sha512 }
}

fn storage(err: sqlx::Error) -> ApiSecretError {
    ApiSecretError::Storage(AccessModelError::Db(err))
}

/// Loads the stored secret, storing `input` first when nothing is stored yet (D2).
///
/// Without input: one SELECT. With input: one `BEGIN IMMEDIATE` transaction that reads the row and inserts it only
/// if there is none; an existing row is never replaced (host recovery does that, docs/deploy/docker.md).
pub async fn bootstrap_api_secret(
    store: &Store,
    mac: &CredentialMac,
    input: Option<ApiSecretInput>,
    now: EpochMillis,
) -> Result<ApiSecretState, ApiSecretError> {
    let Some(input) = input else {
        let mut conn = store.pool().acquire().await.map_err(storage)?;
        let stored = core_auth::load_api_secret(&mut conn)
            .await
            .map_err(ApiSecretError::Storage)?;
        if stored.is_some() {
            tracing::info!("using the stored API secret");
        } else {
            tracing::info!("no API secret is set");
        }
        return Ok(ApiSecretState(stored));
    };

    let var = input.source.var();
    let digests = digests(&input.secret);
    let long_enough = input.secret.expose_secret().chars().count() >= MIN_SECRET_CHARS;
    let mut tx = WriteTx::begin(
        store.pool(),
        store.change_feed(),
        AuditContext {
            actor: Actor::System,
            client_ip: None,
        },
        now,
    )
    .await
    .map_err(storage)?;
    let stored = core_auth::load_api_secret(&mut tx)
        .await
        .map_err(ApiSecretError::Storage)?;
    if let Some(tags) = stored {
        tx.rollback().await.map_err(storage)?;
        if !mac.verify(LABEL_SHA1, digests.sha1.expose_secret(), &tags.sha1) {
            tracing::warn!(
                "{var} differs from the stored API secret and is ignored. To change or recover the secret, \
                 see {RECOVERY_DOCS}"
            );
        } else if input.source == InputSource::Env {
            tracing::warn!(
                "{ENV_API_SECRET} is still set; the stored secret is used: remove it from the environment \
                 (or use {ENV_API_SECRET_FILE})"
            );
        } else {
            tracing::debug!("{ENV_API_SECRET_FILE} matches the stored API secret");
        }
        return Ok(ApiSecretState(Some(tags)));
    }
    if !long_enough {
        tx.rollback().await.map_err(storage)?;
        return Err(ApiSecretError::TooShort { var });
    }
    let tags = ApiSecretTags {
        sha1: mac.tag(LABEL_SHA1, digests.sha1.expose_secret()),
        sha512: mac.tag(LABEL_SHA512, digests.sha512.expose_secret()),
    };
    core_auth::insert_api_secret(&mut tx, &tags)
        .await
        .map_err(ApiSecretError::Storage)?;
    tx.commit()
        .await
        .map_err(|err| storage(err.into_sqlx_error()))?;
    tracing::info!("API secret stored from {var}");
    Ok(ApiSecretState(Some(tags)))
}

/// Random bytes in a secret made by [`reset_api_secret`]: 192 bits, 48 hex characters.
const RESET_SECRET_BYTES: usize = 24;
const _: () = assert!(2 * RESET_SECRET_BYTES >= MIN_SECRET_CHARS);

#[derive(Debug, thiserror::Error)]
pub enum ResetSecretError {
    #[error("cannot reset the API secret")]
    Random(#[source] RandomError),
    /// Before COMMIT (including a database locked past the busy timeout): nothing was stored.
    #[error("cannot reset the API secret")]
    Storage(#[source] AccessModelError),
    /// The COMMIT itself failed or its outcome is unknown: the new secret may be stored.
    #[error(
        "the new API secret may have been stored but could not be shown; run the command again"
    )]
    CommitUnknown(#[source] sqlx::Error),
}

/// Host recovery (D2, `t1scout admin reset-secret`): a new random secret replaces the stored one, with one
/// `reset_secret` audit entry (actor system) in the same `BEGIN IMMEDIATE` transaction. Returns the new secret, to
/// be shown once; only its tags are stored. The running server keeps the tags it loaded until it restarts.
pub async fn reset_api_secret(
    store: &Store,
    mac: &CredentialMac,
    now: EpochMillis,
) -> Result<SecretString, ResetSecretError> {
    let secret = random_lower_hex::<RESET_SECRET_BYTES>().map_err(ResetSecretError::Random)?;
    let digests = digests(&secret);
    let tags = ApiSecretTags {
        sha1: mac.tag(LABEL_SHA1, digests.sha1.expose_secret()),
        sha512: mac.tag(LABEL_SHA512, digests.sha512.expose_secret()),
    };
    let mut tx = WriteTx::begin(
        store.pool(),
        store.change_feed(),
        AuditContext {
            actor: Actor::System,
            client_ip: None,
        },
        now,
    )
    .await
    .map_err(|err| ResetSecretError::Storage(AccessModelError::Db(err)))?;
    core_auth::replace_api_secret(&mut tx, &tags)
        .await
        .map_err(ResetSecretError::Storage)?;
    tx.commit().await.map_err(|err| match err {
        CommitError::Audit(_) => {
            ResetSecretError::Storage(AccessModelError::Db(err.into_sqlx_error()))
        }
        CommitError::Db(source) => ResetSecretError::CommitUnknown(source),
    })?;
    tracing::info!("API secret reset");
    Ok(secret)
}

/// Whether `presented` is the stored secret's SHA-1 hex (any case) or SHA-512 hex (lower case). Branches only on
/// the presented length; the decode and the tag comparison are constant-time.
pub(crate) fn matches(
    mac: &CredentialMac,
    stored: &ApiSecretTags,
    presented: &SecretString,
) -> bool {
    let hex = presented.expose_secret().as_bytes();
    match hex.len() {
        SHA1_HEX_LEN => {
            let mut raw = SecretBox::<[u8; SHA1_LEN]>::default();
            base16ct::mixed::decode(hex, raw.expose_secret_mut()).is_ok()
                && mac.verify(LABEL_SHA1, raw.expose_secret(), &stored.sha1)
        }
        SHA512_HEX_LEN => {
            let mut raw = SecretBox::new(Box::new([0; SHA512_LEN]));
            base16ct::lower::decode(hex, raw.expose_secret_mut()).is_ok()
                && mac.verify(LABEL_SHA512, raw.expose_secret(), &stored.sha512)
        }
        _ => false,
    }
}

/// A `CredentialMac` keyed with a generated pepper; `seed` picks the pepper.
#[cfg(test)]
pub(crate) fn test_mac(seed: u8) -> CredentialMac {
    let hex = |s: u8| -> Option<KeyInput> {
        let text: String = (0..32_u8)
            .map(|i| format!("{:02x}", s.wrapping_mul(31).wrapping_add(i)))
            .collect();
        Some(KeyInput::Text(SecretString::from(text)))
    };
    let keys = crate::keys::Keys::load(crate::keys::KeySources {
        pepper: hex(seed),
        encryption: hex(seed.wrapping_add(100)),
        jwt: hex(seed.wrapping_add(200)),
    })
    .expect("generated keys");
    CredentialMac::new(keys.pepper()).expect("pepper")
}

#[cfg(test)]
pub(crate) mod test_values {
    //! A generated secret (never a real one) and its digests as known-answer literals.

    /// 32 characters.
    pub(crate) const S32: &str = "generated-test-secret-0123456789";
    pub(crate) const S32_SHA1: &str = "ae5ad01564a6e3940e2e88bcb2ab6a28add295cb";
    pub(crate) const S32_SHA512: &str = "cf8d2797134d8a6e53822ec1143ccdb31fc5e5c874f84b3492f1c82d9fc11ef1\
                                         ea965862f89d3d591fdd4bc86ed488034acb589492e64bb103588216ea5116c1";
}

#[cfg(test)]
mod tests;
