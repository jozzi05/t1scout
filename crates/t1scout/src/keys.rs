//! Key material kept outside the database: the pepper (HMAC key for keyed credential hashes), the
//! AES-256-GCM key for encrypted token copies and the HS256 JWT signing key (auth spec D2, D3).
//!
//! Each key is 32 bytes and comes either from a file given by a `*_FILE` setting (e.g. a Docker secret)
//! or from `<data_dir>/keys/<name>.key`:
//!
//! - Data-dir keys are generated together on first start, when none of them exists yet. If some exist and
//!   others are missing (a lost file, a half-restored backup), startup is refused: a fresh key would make
//!   every credential stored with the old one unusable without any error. Keys given by `*_FILE` are never
//!   created and do not count for that rule; a missing `*_FILE` is a startup error.
//! - Creation writes a temporary file (`create_new`, mode `0600`, `sync_all`) and hard-links it to the final
//!   name, so an existing key is never overwritten; if the final file already exists the existing key wins.
//!   The keys directory is locked only while a key is missing, so two processes or threads starting on one
//!   data directory end up with the same keys. If first-start creation fails part-way, the key files linked
//!   in that call are removed.
//! - The keys directory must be accessible by its owner only (`mode & 0o077 == 0`); a symlink to such a
//!   directory is allowed. Data-dir keys must be regular files (no symlinks) readable by their owner only
//!   (`mode & 0o077 == 0`). `*_FILE` keys may be symlinks (Kubernetes secret mounts) but must resolve to a
//!   regular file that is not group- or world-writable. Type, mode and length are checked on the opened
//!   handle.
//! - File format: exactly 32 raw bytes, or 64 hex characters (either case) followed by at most one `\n`.
//!   Generated files are raw. At most 66 bytes are read, so a huge file or device cannot stall startup.
//! - No two keys may be equal. Key bytes never appear in logs, errors or `Debug` output.
//!
//! Non-Unix targets: files are created without a mode, modes are not checked, the keys directory is not
//! locked and not fsynced. Linux is the deployment target.
//!
//! Key creation will record an audit entry once the audit log (#161) exists (ADR 0003: security events).

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use secrecy::{ExposeSecret, ExposeSecretMut, SecretBox};

/// Length of every key in bytes.
pub const KEY_LEN: usize = 32;
/// Name of the keys directory inside the data directory.
pub const KEYS_DIR_NAME: &str = "keys";

/// 64 hex characters plus `\n` is the longest valid file (65 bytes); reading 66 proves too long.
const MAX_READ: usize = 2 * KEY_LEN + 2;

/// Where each key comes from. Keys without a `*_FILE` path live in `keys_dir`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeySources {
    pub keys_dir: PathBuf,
    pub pepper_file: Option<PathBuf>,
    pub encryption_key_file: Option<PathBuf>,
    pub jwt_key_file: Option<PathBuf>,
}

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

impl Keys {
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Pepper,
    Encryption,
    Jwt,
}

impl Kind {
    const ALL: [Self; 3] = [Self::Pepper, Self::Encryption, Self::Jwt];

    fn file_name(self) -> &'static str {
        match self {
            Self::Pepper => "pepper.key",
            Self::Encryption => "encryption.key",
            Self::Jwt => "jwt.key",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Pepper => "pepper",
            Self::Encryption => "encryption key",
            Self::Jwt => "JWT signing key",
        }
    }

    fn override_path(self, sources: &KeySources) -> Option<&Path> {
        match self {
            Self::Pepper => sources.pepper_file.as_deref(),
            Self::Encryption => sources.encryption_key_file.as_deref(),
            Self::Jwt => sources.jwt_key_file.as_deref(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum KeyError {
    #[error("cannot create the keys directory '{}'", path.display())]
    CreateDir {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("cannot open the keys directory '{}'", path.display())]
    OpenDir {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error(
        "keys directory '{}' has mode {mode:04o} but must be accessible by its owner only: run `chmod 700 {}`",
        path.display(),
        path.display()
    )]
    DirPermissions { path: PathBuf, mode: u32 },
    #[error("cannot lock the keys directory '{}'", path.display())]
    Lock {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("cannot read key file '{}'", path.display())]
    Read {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("cannot write key file '{}'", path.display())]
    Write {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("cannot generate a random key")]
    Random {
        #[source]
        source: getrandom::Error,
    },
    #[error("key file '{}' does not exist (keys given by a *_FILE setting are never created)", path.display())]
    Missing { path: PathBuf },
    #[error(
        "key files missing in '{}': {}; other keys exist there, so a new key would make stored credentials unusable: restore the keys directory from its backup",
        dir.display(),
        missing.join(", ")
    )]
    Incomplete { dir: PathBuf, missing: Vec<String> },
    #[error("key file '{}' is not a regular file", path.display())]
    NotRegularFile { path: PathBuf },
    #[error("key file '{}' is a symlink; keys in the data directory must be regular files", path.display())]
    Symlink { path: PathBuf },
    #[error("key file '{}' has mode {mode:04o} but must be readable by its owner only: run `chmod 600 {}`", path.display(), path.display())]
    Permissions { path: PathBuf, mode: u32 },
    #[error("key file '{}' has mode {mode:04o} and is group- or world-writable: run `chmod go-w {}`", path.display(), path.display())]
    Writable { path: PathBuf, mode: u32 },
    #[error(
        "key file '{}' is not a valid key ({len} bytes read): expected exactly {KEY_LEN} raw bytes, or {} hex characters optionally followed by one newline",
        path.display(),
        2 * KEY_LEN
    )]
    Format { path: PathBuf, len: usize },
    #[error("the {first} and the {second} are the same key; each must be different")]
    Duplicate {
        first: &'static str,
        second: &'static str,
    },
}

/// Load the keys from `sources`, generating the data-dir keys on first start. Blocking (std fs): call it
/// through `tokio::task::spawn_blocking` from async code.
pub fn load_or_create(sources: &KeySources) -> Result<Keys, KeyError> {
    // `*_FILE` keys first: a missing one must fail before anything is created.
    let mut slots: [Option<Key>; 3] = [None, None, None];
    let mut in_dir = Vec::new();
    for (slot, kind) in slots.iter_mut().zip(Kind::ALL) {
        match kind.override_path(sources) {
            Some(path) => *slot = Some(load_file_key(path)?),
            None => in_dir.push(kind),
        }
    }
    if !in_dir.is_empty() {
        // Compare `*_FILE` keys before creating anything: two equal files must not leave the third key on disk.
        {
            let from_files: Vec<(Kind, &Key)> = Kind::ALL
                .into_iter()
                .zip(slots.iter())
                .filter_map(|(kind, slot)| slot.as_ref().map(|key| (kind, key)))
                .collect();
            check_distinct_refs(&from_files)?;
        }
        for (kind, key) in load_or_create_in_dir(&sources.keys_dir, &in_dir)? {
            if let Some(slot) = Kind::ALL
                .iter()
                .position(|k| *k == kind)
                .and_then(|index| slots.get_mut(index))
            {
                *slot = Some(key);
            }
        }
    }

    let [Some(pepper), Some(encryption), Some(jwt)] = slots else {
        // Not reachable: every kind comes from its `*_FILE` or from the keys directory.
        return Err(KeyError::Incomplete {
            dir: sources.keys_dir.clone(),
            missing: Kind::ALL
                .iter()
                .map(|kind| kind.file_name().to_owned())
                .collect(),
        });
    };
    let keys = Keys {
        pepper,
        encryption,
        jwt,
    };
    check_distinct(&keys)?;
    Ok(keys)
}

fn check_distinct(keys: &Keys) -> Result<(), KeyError> {
    check_distinct_refs(&[
        (Kind::Pepper, keys.pepper()),
        (Kind::Encryption, keys.encryption()),
        (Kind::Jwt, keys.jwt()),
    ])
}

fn check_distinct_refs(keys: &[(Kind, &Key)]) -> Result<(), KeyError> {
    for (i, (first, a)) in keys.iter().enumerate() {
        for (second, b) in keys.iter().skip(i + 1) {
            if a.expose_secret() == b.expose_secret() {
                return Err(KeyError::Duplicate {
                    first: first.label(),
                    second: second.label(),
                });
            }
        }
    }
    Ok(())
}

fn load_or_create_in_dir(dir: &Path, kinds: &[Kind]) -> Result<Vec<(Kind, Key)>, KeyError> {
    prepare_keys_dir(dir)?;

    // Locking is only needed to serialise creation. Loading an existing set must work on mounts
    // that reject `flock`.
    if missing_keys(dir, kinds)?.is_empty() {
        let handle = open_dir(dir)?;
        ensure_owner_only(dir, &handle)?;
        return load_dir_keys(dir, kinds);
    }

    // Held until return: another start may be creating the files, so re-check under the lock.
    let lock = lock_dir(dir)?;
    if let Some(handle) = lock.as_ref() {
        ensure_owner_only(dir, handle)?;
    }
    let missing = missing_keys(dir, kinds)?;
    if missing.is_empty() {
        load_dir_keys(dir, kinds)
    } else if missing.len() == kinds.len() {
        create_keys(dir, kinds)
    } else {
        Err(KeyError::Incomplete {
            dir: dir.to_path_buf(),
            missing: missing
                .iter()
                .map(|kind| kind.file_name().to_owned())
                .collect(),
        })
    }
}

fn prepare_keys_dir(dir: &Path) -> Result<(), KeyError> {
    let dir_existed = dir.exists();
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir).map_err(|source| KeyError::CreateDir {
        path: dir.to_path_buf(),
        source,
    })?;
    if !dir_existed && let Some(parent) = dir.parent() {
        sync_dir(parent)?;
    }
    Ok(())
}

fn open_dir(dir: &Path) -> Result<File, KeyError> {
    File::open(dir).map_err(|source| KeyError::OpenDir {
        path: dir.to_path_buf(),
        source,
    })
}

/// `mode` is read from the opened directory, so a symlink `keys/` path is followed.
fn ensure_owner_only(dir: &Path, handle: &File) -> Result<(), KeyError> {
    #[cfg(unix)]
    {
        let meta = handle.metadata().map_err(|source| KeyError::OpenDir {
            path: dir.to_path_buf(),
            source,
        })?;
        let mode = std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o7777;
        if mode & 0o077 != 0 {
            return Err(KeyError::DirPermissions {
                path: dir.to_path_buf(),
                mode,
            });
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (dir, handle);
    }
    Ok(())
}

fn missing_keys(dir: &Path, kinds: &[Kind]) -> Result<Vec<Kind>, KeyError> {
    let mut missing = Vec::new();
    for &kind in kinds {
        let path = dir.join(kind.file_name());
        match fs::symlink_metadata(&path) {
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => missing.push(kind),
            Err(source) => return Err(KeyError::Read { path, source }),
        }
    }
    Ok(missing)
}

fn load_dir_keys(dir: &Path, kinds: &[Kind]) -> Result<Vec<(Kind, Key)>, KeyError> {
    kinds
        .iter()
        .map(|&kind| Ok((kind, load_dir_key(&dir.join(kind.file_name()))?)))
        .collect()
}

fn create_keys(dir: &Path, kinds: &[Kind]) -> Result<Vec<(Kind, Key)>, KeyError> {
    let mut created = Vec::with_capacity(kinds.len());
    for &kind in kinds {
        match create_key(dir, kind) {
            Ok(key) => created.push((kind, key)),
            Err(err) => {
                // These files were never handed out. Remove them so the next start is a first start.
                rollback_created(
                    dir,
                    created
                        .iter()
                        .map(|(created_kind, _)| *created_kind)
                        .chain([kind]),
                );
                return Err(err);
            }
        }
    }
    sync_dir(dir)?;
    tracing::info!(
        path = %dir.display(),
        "created key files; back up the keys directory separately from the database"
    );
    Ok(created)
}

fn rollback_created(dir: &Path, kinds: impl IntoIterator<Item = Kind>) {
    for kind in kinds {
        let path = dir.join(kind.file_name());
        if let Err(err) = fs::remove_file(&path)
            && err.kind() != io::ErrorKind::NotFound
        {
            tracing::error!(
                path = %path.display(),
                error = %err,
                "failed to remove a key file created during a failed first start"
            );
        }
    }
    if let Err(err) = sync_dir(dir) {
        tracing::error!(
            path = %dir.display(),
            error = %err,
            "failed to sync the keys directory after rolling back a failed first start"
        );
    }
}

/// Generate one key and link it into place. If the final file already exists, the existing key is loaded.
fn create_key(dir: &Path, kind: Kind) -> Result<Key, KeyError> {
    let path = dir.join(kind.file_name());
    let tmp = dir.join(format!("{}.tmp", kind.file_name()));
    let write_err = |source| KeyError::Write {
        path: tmp.clone(),
        source,
    };

    let mut secret = SecretBox::<[u8; KEY_LEN]>::default();
    getrandom::fill(secret.expose_secret_mut()).map_err(|source| KeyError::Random { source })?;

    // A temporary file left by a crash is never a key: remove it.
    remove_if_exists(&tmp).map_err(write_err)?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let written = options.open(&tmp).and_then(|mut file| {
        file.write_all(secret.expose_secret())?;
        file.sync_all()
    });
    let linked = written.and_then(|()| fs::hard_link(&tmp, &path));
    let removed = remove_if_exists(&tmp);

    match linked {
        Ok(()) => {
            removed.map_err(write_err)?;
            Ok(Key(secret))
        }
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
            removed.map_err(write_err)?;
            load_dir_key(&path)
        }
        Err(source) => Err(KeyError::Write { path, source }),
    }
}

fn remove_if_exists(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

/// A key in the data directory: a regular file (no symlink), owner-only.
fn load_dir_key(path: &Path) -> Result<Key, KeyError> {
    let read_err = |source| KeyError::Read {
        path: path.to_path_buf(),
        source,
    };
    let link_meta = fs::symlink_metadata(path).map_err(read_err)?;
    if link_meta.file_type().is_symlink() {
        return Err(KeyError::Symlink {
            path: path.to_path_buf(),
        });
    }
    if !link_meta.is_file() {
        return Err(KeyError::NotRegularFile {
            path: path.to_path_buf(),
        });
    }
    let file = File::open(path).map_err(read_err)?;
    let meta = file.metadata().map_err(read_err)?;
    if !meta.is_file() || !same_file(&link_meta, &meta) {
        return Err(KeyError::NotRegularFile {
            path: path.to_path_buf(),
        });
    }
    #[cfg(unix)]
    {
        let mode = std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o7777;
        if mode & 0o077 != 0 {
            return Err(KeyError::Permissions {
                path: path.to_path_buf(),
                mode,
            });
        }
    }
    let key = read_key(file, path)?;
    tracing::debug!(path = %path.display(), "loaded key file");
    Ok(key)
}

/// A key given by a `*_FILE` setting: symlinks followed, must be a regular file, not group/world-writable.
fn load_file_key(path: &Path) -> Result<Key, KeyError> {
    let read_err = |source: io::Error| {
        if source.kind() == io::ErrorKind::NotFound {
            KeyError::Missing {
                path: path.to_path_buf(),
            }
        } else {
            KeyError::Read {
                path: path.to_path_buf(),
                source,
            }
        }
    };
    // Checked before opening: opening a FIFO for reading blocks until a writer appears.
    let path_meta = fs::metadata(path).map_err(read_err)?;
    if !path_meta.is_file() {
        return Err(KeyError::NotRegularFile {
            path: path.to_path_buf(),
        });
    }
    let file = File::open(path).map_err(read_err)?;
    let meta = file.metadata().map_err(read_err)?;
    if !meta.is_file() || !same_file(&path_meta, &meta) {
        return Err(KeyError::NotRegularFile {
            path: path.to_path_buf(),
        });
    }
    #[cfg(unix)]
    {
        let mode = std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o7777;
        if mode & 0o022 != 0 {
            return Err(KeyError::Writable {
                path: path.to_path_buf(),
                mode,
            });
        }
    }
    let key = read_key(file, path)?;
    tracing::debug!(path = %path.display(), "loaded key file");
    Ok(key)
}

#[cfg(unix)]
fn same_file(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    a.dev() == b.dev() && a.ino() == b.ino()
}

#[cfg(not(unix))]
fn same_file(_: &fs::Metadata, _: &fs::Metadata) -> bool {
    true
}

fn read_key(file: File, path: &Path) -> Result<Key, KeyError> {
    let mut buf = secrecy::zeroize::Zeroizing::new([0u8; MAX_READ]);
    let mut len = 0;
    let mut reader = file.take(MAX_READ as u64);
    while let Some(rest) = buf.get_mut(len..)
        && !rest.is_empty()
    {
        match reader.read(rest) {
            Ok(0) => break,
            Ok(n) => len += n,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(source) => {
                return Err(KeyError::Read {
                    path: path.to_path_buf(),
                    source,
                });
            }
        }
    }
    buf.get(..len)
        .and_then(parse_key)
        .ok_or_else(|| KeyError::Format {
            path: path.to_path_buf(),
            len,
        })
}

/// Exactly 32 raw bytes, or 64 hex characters (either case) followed by at most one `\n`.
fn parse_key(bytes: &[u8]) -> Option<Key> {
    let hex = match bytes {
        raw if raw.len() == KEY_LEN => {
            let mut secret = SecretBox::<[u8; KEY_LEN]>::default();
            secret.expose_secret_mut().copy_from_slice(raw);
            return Some(Key(secret));
        }
        [hex @ .., b'\n'] if hex.len() == 2 * KEY_LEN => hex,
        hex if hex.len() == 2 * KEY_LEN => hex,
        _ => return None,
    };
    let mut secret = SecretBox::<[u8; KEY_LEN]>::default();
    base16ct::mixed::decode(hex, secret.expose_secret_mut()).ok()?;
    Some(Key(secret))
}

#[cfg(unix)]
fn sync_dir(dir: &Path) -> Result<(), KeyError> {
    File::open(dir)
        .and_then(|handle| handle.sync_all())
        .map_err(|source| KeyError::Write {
            path: dir.to_path_buf(),
            source,
        })
}

#[cfg(not(unix))]
fn sync_dir(_: &Path) -> Result<(), KeyError> {
    Ok(())
}

#[cfg(unix)]
fn lock_dir(dir: &Path) -> Result<Option<File>, KeyError> {
    let handle = File::open(dir).map_err(|source| KeyError::Lock {
        path: dir.to_path_buf(),
        source,
    })?;
    handle.lock().map_err(|source| KeyError::Lock {
        path: dir.to_path_buf(),
        source,
    })?;
    Ok(Some(handle))
}

#[cfg(not(unix))]
fn lock_dir(_: &Path) -> Result<Option<File>, KeyError> {
    Ok(None)
}

#[cfg(all(test, unix))]
#[allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] fns; a failed unwrap fails the test"
)]
mod tests {
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::process::Command;
    use std::sync::{Arc, Barrier};
    use std::thread;

    use tempfile::TempDir;

    use super::*;

    const FILE_NAMES: [&str; 3] = ["pepper.key", "encryption.key", "jwt.key"];

    fn dir_sources(root: &TempDir) -> KeySources {
        KeySources {
            keys_dir: root.path().join(KEYS_DIR_NAME),
            pepper_file: None,
            encryption_key_file: None,
            jwt_key_file: None,
        }
    }

    fn mode(path: &Path) -> u32 {
        fs::symlink_metadata(path).unwrap().permissions().mode() & 0o7777
    }

    fn set_mode(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    fn lower_hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Writes a key file with `content` and `mode` under `root`.
    fn write_file(root: &TempDir, name: &str, content: &[u8], mode: u32) -> PathBuf {
        let path = root.path().join(name);
        fs::write(&path, content).unwrap();
        set_mode(&path, mode);
        path
    }

    fn bytes(key: &Key) -> [u8; KEY_LEN] {
        *key.expose_secret()
    }

    fn all_bytes(keys: &Keys) -> [[u8; KEY_LEN]; 3] {
        [
            bytes(keys.pepper()),
            bytes(keys.encryption()),
            bytes(keys.jwt()),
        ]
    }

    /// Distinct, recognisable key bytes for `*_FILE` tests.
    fn sample(seed: u8) -> [u8; KEY_LEN] {
        std::array::from_fn(|i| seed.wrapping_mul(31).wrapping_add(u8::try_from(i).unwrap()))
    }

    /// `*_FILE` sources for all three keys with valid distinct contents.
    fn file_sources(root: &TempDir) -> KeySources {
        KeySources {
            keys_dir: root.path().join(KEYS_DIR_NAME),
            pepper_file: Some(write_file(root, "pepper", &sample(1), 0o400)),
            encryption_key_file: Some(write_file(root, "encryption", &sample(2), 0o400)),
            jwt_key_file: Some(write_file(root, "jwt", &sample(3), 0o400)),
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

    #[test]
    fn first_start_creates_owner_only_distinct_keys() {
        let root = TempDir::new().unwrap();
        let sources = dir_sources(&root);
        let keys = load_or_create(&sources).unwrap();

        assert_eq!(mode(&sources.keys_dir), 0o700);
        let on_disk: Vec<Vec<u8>> = FILE_NAMES
            .iter()
            .map(|name| {
                let path = sources.keys_dir.join(name);
                assert_eq!(mode(&path), 0o600, "{name}");
                fs::read(&path).unwrap()
            })
            .collect();
        for content in &on_disk {
            assert_eq!(content.len(), KEY_LEN);
        }
        let [pepper, encryption, jwt] = all_bytes(&keys);
        assert_eq!(
            on_disk,
            vec![pepper.to_vec(), encryption.to_vec(), jwt.to_vec()]
        );
        assert_ne!(pepper, encryption);
        assert_ne!(pepper, jwt);
        assert_ne!(encryption, jwt);
        let mut entries: Vec<String> = fs::read_dir(&sources.keys_dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        entries.sort();
        assert_eq!(entries, ["encryption.key", "jwt.key", "pepper.key"]);
    }

    #[test]
    fn second_start_reuses_keys_unchanged() {
        let root = TempDir::new().unwrap();
        let sources = dir_sources(&root);
        let first = all_bytes(&load_or_create(&sources).unwrap());
        let stamps: Vec<_> = FILE_NAMES
            .iter()
            .map(|name| {
                fs::metadata(sources.keys_dir.join(name))
                    .unwrap()
                    .modified()
                    .unwrap()
            })
            .collect();

        let second = all_bytes(&load_or_create(&sources).unwrap());

        assert_eq!(first, second);
        for (name, stamp) in FILE_NAMES.iter().zip(stamps) {
            let path = sources.keys_dir.join(name);
            assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), stamp);
            assert_eq!(mode(&path), 0o600);
        }
    }

    #[test]
    fn partial_key_set_is_refused_and_not_completed() {
        let root = TempDir::new().unwrap();
        let sources = dir_sources(&root);
        load_or_create(&sources).unwrap();
        let missing = sources.keys_dir.join("encryption.key");
        fs::remove_file(&missing).unwrap();

        let err = load_or_create(&sources).unwrap_err();

        assert!(matches!(err, KeyError::Incomplete { .. }), "{err:?}");
        let msg = err.to_string();
        assert!(msg.contains("encryption.key"), "{msg}");
        assert!(msg.contains("restore"), "{msg}");
        assert!(!missing.exists(), "the missing key must not be created");
    }

    #[test]
    fn data_dir_key_readable_by_others_is_refused() {
        for bad in [0o644, 0o640] {
            let root = TempDir::new().unwrap();
            let sources = dir_sources(&root);
            load_or_create(&sources).unwrap();
            let path = sources.keys_dir.join("jwt.key");
            let before = fs::read(&path).unwrap();
            set_mode(&path, bad);

            let err = load_or_create(&sources).unwrap_err();

            assert!(matches!(err, KeyError::Permissions { .. }), "{err:?}");
            let msg = err.to_string();
            assert!(msg.contains(&path.display().to_string()), "{msg}");
            assert!(
                msg.contains(&format!("chmod 600 {}", path.display())),
                "{msg}"
            );
            assert_eq!(fs::read(&path).unwrap(), before);
        }
    }

    #[test]
    fn data_dir_key_with_mode_0400_is_accepted() {
        let root = TempDir::new().unwrap();
        let sources = dir_sources(&root);
        let first = all_bytes(&load_or_create(&sources).unwrap());
        for name in FILE_NAMES {
            set_mode(&sources.keys_dir.join(name), 0o400);
        }
        assert_eq!(all_bytes(&load_or_create(&sources).unwrap()), first);
    }

    #[test]
    fn data_dir_key_that_is_a_symlink_is_refused() {
        let root = TempDir::new().unwrap();
        let sources = dir_sources(&root);
        load_or_create(&sources).unwrap();
        let path = sources.keys_dir.join("pepper.key");
        let target = root.path().join("elsewhere.key");
        fs::rename(&path, &target).unwrap();
        symlink(&target, &path).unwrap();

        let err = load_or_create(&sources).unwrap_err();
        assert!(matches!(err, KeyError::Symlink { .. }), "{err:?}");
        assert!(err.to_string().contains("pepper.key"));
    }

    #[test]
    fn data_dir_key_that_is_a_directory_is_refused() {
        let root = TempDir::new().unwrap();
        let sources = dir_sources(&root);
        load_or_create(&sources).unwrap();
        let path = sources.keys_dir.join("pepper.key");
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();

        let err = load_or_create(&sources).unwrap_err();
        assert!(matches!(err, KeyError::NotRegularFile { .. }), "{err:?}");
    }

    #[test]
    fn malformed_keys_are_refused_without_echoing_content() {
        let hex64 = lower_hex(&sample(9));
        let mut non_hex = hex64.clone().into_bytes();
        non_hex[10] = b'g';
        let cases: Vec<Vec<u8>> = vec![
            sample(9)[..31].to_vec(),
            [sample(9).as_slice(), b"x"].concat(),
            hex64.as_bytes()[..63].to_vec(),
            format!("{hex64}a").into_bytes(),
            format!("{hex64}\n\n").into_bytes(),
            format!("{hex64}\r\n").into_bytes(),
            non_hex,
        ];
        for content in cases {
            let root = TempDir::new().unwrap();
            let mut sources = file_sources(&root);
            sources.pepper_file = Some(write_file(&root, "bad", &content, 0o400));

            let err = load_or_create(&sources).unwrap_err();

            assert!(
                matches!(err, KeyError::Format { len, .. } if len == content.len()),
                "{err:?} for {} bytes",
                content.len()
            );
            for text in [err.to_string(), format!("{err:?}")] {
                assert_leaks_nothing(&text, &sample(9));
                assert!(!text.contains(&hex64[..16]), "content leaked: {text}");
            }
        }
    }

    #[test]
    fn file_key_missing_is_an_error_and_creates_nothing() {
        let root = TempDir::new().unwrap();
        let mut sources = dir_sources(&root);
        let missing = root.path().join("secrets").join("pepper");
        sources.pepper_file = Some(missing.clone());

        let err = load_or_create(&sources).unwrap_err();

        assert!(matches!(err, KeyError::Missing { .. }), "{err:?}");
        assert!(err.to_string().contains(&missing.display().to_string()));
        assert!(!missing.exists());
        assert!(!sources.keys_dir.exists(), "no key may be generated");
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
    }

    #[test]
    fn file_key_accepts_hex_with_newline_and_raw_bytes() {
        let root = TempDir::new().unwrap();
        let mut sources = file_sources(&root);
        let hex = format!("{}\n", lower_hex(&sample(4)).to_uppercase());
        sources.pepper_file = Some(write_file(&root, "hex", hex.as_bytes(), 0o400));
        let plain_hex = lower_hex(&sample(5));
        sources.encryption_key_file = Some(write_file(&root, "plain", plain_hex.as_bytes(), 0o400));

        let keys = load_or_create(&sources).unwrap();

        assert_eq!(all_bytes(&keys), [sample(4), sample(5), sample(3)]);
    }

    #[test]
    fn file_key_modes() {
        for (file_mode, accepted) in [
            (0o444, true),
            (0o400, true),
            (0o640, true),
            (0o664, false),
            (0o646, false),
        ] {
            let root = TempDir::new().unwrap();
            let sources = file_sources(&root);
            set_mode(sources.jwt_key_file.as_deref().unwrap(), file_mode);

            let result = load_or_create(&sources);

            if accepted {
                assert!(result.is_ok(), "mode {file_mode:o}: {result:?}");
            } else {
                let err = result.unwrap_err();
                assert!(
                    matches!(err, KeyError::Writable { .. }),
                    "mode {file_mode:o}: {err:?}"
                );
                assert!(err.to_string().contains("chmod go-w"));
            }
        }
    }

    #[test]
    fn file_key_symlink_to_regular_file_is_accepted() {
        let root = TempDir::new().unwrap();
        let mut sources = file_sources(&root);
        let link = root.path().join("link");
        symlink(sources.pepper_file.as_deref().unwrap(), &link).unwrap();
        sources.pepper_file = Some(link);

        let keys = load_or_create(&sources).unwrap();
        assert_eq!(bytes(keys.pepper()), sample(1));
    }

    #[test]
    fn file_key_directory_or_fifo_is_refused() {
        let root = TempDir::new().unwrap();
        let dir = root.path().join("dir");
        fs::create_dir(&dir).unwrap();
        let fifo = root.path().join("fifo");
        let status = Command::new("mkfifo").arg(&fifo).status().unwrap();
        assert!(status.success());

        for path in [dir, fifo] {
            let keys_root = TempDir::new().unwrap();
            let mut sources = file_sources(&keys_root);
            sources.pepper_file = Some(path.clone());
            let err = load_or_create(&sources).unwrap_err();
            assert!(
                matches!(err, KeyError::NotRegularFile { .. }),
                "{}: {err:?}",
                path.display()
            );
        }
    }

    #[test]
    fn huge_file_key_is_a_format_error() {
        let root = TempDir::new().unwrap();
        let mut sources = file_sources(&root);
        sources.pepper_file = Some(write_file(&root, "huge", &vec![b'a'; 1 << 20], 0o400));

        let err = load_or_create(&sources).unwrap_err();
        assert!(
            matches!(err, KeyError::Format { len: MAX_READ, .. }),
            "{err:?}"
        );
    }

    #[test]
    fn equal_keys_are_refused() {
        let root = TempDir::new().unwrap();
        let mut sources = file_sources(&root);
        sources.jwt_key_file = sources.pepper_file.clone();
        let err = load_or_create(&sources).unwrap_err();
        assert!(matches!(err, KeyError::Duplicate { .. }), "{err:?}");
        let msg = err.to_string();
        assert!(
            msg.contains("pepper") && msg.contains("JWT signing key"),
            "{msg}"
        );

        let root = TempDir::new().unwrap();
        let mut sources = file_sources(&root);
        sources.encryption_key_file = Some(write_file(&root, "copy", &sample(1), 0o400));
        let err = load_or_create(&sources).unwrap_err();
        assert!(matches!(err, KeyError::Duplicate { .. }), "{err:?}");
        assert_leaks_nothing(&err.to_string(), &sample(1));
    }

    #[test]
    fn file_keys_do_not_count_for_the_partial_set_rule() {
        let root = TempDir::new().unwrap();
        let mut sources = dir_sources(&root);
        sources.pepper_file = Some(write_file(&root, "pepper", &sample(1), 0o400));

        let first = all_bytes(&load_or_create(&sources).unwrap());

        assert_eq!(first[0], sample(1));
        assert!(!sources.keys_dir.join("pepper.key").exists());
        assert!(sources.keys_dir.join("encryption.key").is_file());
        assert!(sources.keys_dir.join("jwt.key").is_file());
        assert_eq!(all_bytes(&load_or_create(&sources).unwrap()), first);
    }

    #[test]
    fn failed_first_start_rolls_back_keys_created_in_that_call() {
        let root = TempDir::new().unwrap();
        let sources = dir_sources(&root);
        fs::create_dir(&sources.keys_dir).unwrap();
        set_mode(&sources.keys_dir, 0o700);
        // A directory in place of the second key's temporary file fails creation after pepper.key is linked.
        let tmp = sources.keys_dir.join("encryption.key.tmp");
        fs::create_dir(&tmp).unwrap();

        let err = load_or_create(&sources).unwrap_err();

        assert!(matches!(err, KeyError::Write { .. }), "{err:?}");
        assert!(err.to_string().contains("encryption.key.tmp"), "{err}");
        let key_files: Vec<_> = fs::read_dir(&sources.keys_dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name.ends_with(".key"))
            .collect();
        assert!(key_files.is_empty(), "{key_files:?}");

        fs::remove_dir(&tmp).unwrap();
        let keys = load_or_create(&sources).unwrap();
        for name in FILE_NAMES {
            let path = sources.keys_dir.join(name);
            assert_eq!(mode(&path), 0o600, "{name}");
            assert_eq!(fs::read(&path).unwrap().len(), KEY_LEN);
        }
        assert_eq!(
            all_bytes(&load_or_create(&sources).unwrap()),
            all_bytes(&keys)
        );
    }

    #[test]
    fn keys_directory_mode_0777_is_refused() {
        assert_loose_keys_dir_refused(0o777);
    }

    #[test]
    fn keys_directory_mode_0755_is_refused() {
        assert_loose_keys_dir_refused(0o755);
    }

    fn assert_loose_keys_dir_refused(dir_mode: u32) {
        let root = TempDir::new().unwrap();
        let sources = dir_sources(&root);
        fs::create_dir(&sources.keys_dir).unwrap();
        set_mode(&sources.keys_dir, dir_mode);

        let err = load_or_create(&sources).unwrap_err();

        assert!(
            matches!(err, KeyError::DirPermissions { mode, .. } if mode & 0o777 == dir_mode),
            "mode {dir_mode:o}: {err:?}"
        );
        let msg = err.to_string();
        assert!(
            msg.contains(&format!("chmod 700 {}", sources.keys_dir.display())),
            "{msg}"
        );
        for name in FILE_NAMES {
            assert!(!sources.keys_dir.join(name).exists(), "{name}");
        }
    }

    #[test]
    fn keys_directory_mode_0700_is_accepted() {
        let root = TempDir::new().unwrap();
        let sources = dir_sources(&root);
        fs::create_dir(&sources.keys_dir).unwrap();
        set_mode(&sources.keys_dir, 0o700);

        let keys = load_or_create(&sources).unwrap();

        assert_eq!(mode(&sources.keys_dir), 0o700);
        for name in FILE_NAMES {
            assert!(sources.keys_dir.join(name).is_file(), "{name}");
        }
        assert_eq!(
            all_bytes(&load_or_create(&sources).unwrap()),
            all_bytes(&keys)
        );
    }

    #[test]
    fn existing_keys_in_a_group_accessible_directory_are_refused() {
        let root = TempDir::new().unwrap();
        let sources = dir_sources(&root);
        let first = all_bytes(&load_or_create(&sources).unwrap());
        set_mode(&sources.keys_dir, 0o777);

        let err = load_or_create(&sources).unwrap_err();

        assert!(matches!(err, KeyError::DirPermissions { .. }), "{err:?}");
        assert!(err.to_string().contains("chmod 700"), "{err}");
        for name in FILE_NAMES {
            assert!(sources.keys_dir.join(name).is_file(), "{name}");
        }
        set_mode(&sources.keys_dir, 0o700);
        assert_eq!(all_bytes(&load_or_create(&sources).unwrap()), first);
    }

    #[test]
    fn symlinked_keys_directory_with_mode_0700_is_accepted() {
        let root = TempDir::new().unwrap();
        let real = root.path().join("real-keys");
        fs::create_dir(&real).unwrap();
        set_mode(&real, 0o700);
        let sources = dir_sources(&root);
        symlink(&real, &sources.keys_dir).unwrap();

        load_or_create(&sources).unwrap();

        for name in FILE_NAMES {
            assert!(real.join(name).is_file(), "{name}");
        }
        assert_eq!(mode(&real), 0o700);
    }

    #[test]
    fn equal_file_keys_are_refused_before_data_dir_keys_are_created() {
        let root = TempDir::new().unwrap();
        let mut sources = dir_sources(&root);
        let shared = write_file(&root, "shared", &sample(1), 0o400);
        sources.pepper_file = Some(shared.clone());
        sources.encryption_key_file = Some(shared);

        let err = load_or_create(&sources).unwrap_err();

        assert!(matches!(err, KeyError::Duplicate { .. }), "{err:?}");
        let msg = err.to_string();
        assert!(
            msg.contains("pepper") && msg.contains("encryption key"),
            "{msg}"
        );
        assert_leaks_nothing(&msg, &sample(1));
        assert!(
            !sources.keys_dir.exists(),
            "the data-dir key must not be created"
        );
    }

    #[test]
    fn stale_temp_file_does_not_block_creation() {
        for stale_mode in [0o000, 0o644] {
            let root = TempDir::new().unwrap();
            let sources = dir_sources(&root);
            fs::create_dir(&sources.keys_dir).unwrap();
            set_mode(&sources.keys_dir, 0o700);
            let tmp = sources.keys_dir.join("pepper.key.tmp");
            fs::write(&tmp, b"half-written").unwrap();
            set_mode(&tmp, stale_mode);

            let keys = load_or_create(&sources).unwrap();

            let path = sources.keys_dir.join("pepper.key");
            assert_eq!(mode(&path), 0o600);
            assert_eq!(fs::read(&path).unwrap(), bytes(keys.pepper()));
            assert!(!tmp.exists(), "temporary file must be removed");
        }
    }

    #[test]
    fn concurrent_first_starts_agree_on_the_keys() {
        let root = TempDir::new().unwrap();
        let sources = dir_sources(&root);
        let barrier = Arc::new(Barrier::new(2));
        let handles: Vec<_> = (0..2)
            .map(|_| {
                let sources = sources.clone();
                let barrier = Arc::clone(&barrier);
                thread::spawn(move || {
                    barrier.wait();
                    all_bytes(&load_or_create(&sources).unwrap())
                })
            })
            .collect();
        let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();

        assert_eq!(results[0], results[1]);
        let on_disk: Vec<Vec<u8>> = FILE_NAMES
            .iter()
            .map(|name| fs::read(sources.keys_dir.join(name)).unwrap())
            .collect();
        let expected: Vec<Vec<u8>> = results[0].iter().map(|key| key.to_vec()).collect();
        assert_eq!(on_disk, expected);
    }

    #[test]
    fn debug_output_contains_no_key_bytes() {
        let root = TempDir::new().unwrap();
        let keys = load_or_create(&dir_sources(&root)).unwrap();
        let keys_debug = format!("{keys:?}");
        for key in [keys.pepper(), keys.encryption(), keys.jwt()] {
            let key_debug = format!("{key:?}");
            assert_eq!(key_debug, "Key(<redacted>)");
            assert_leaks_nothing(&keys_debug, &bytes(key));
            assert_leaks_nothing(&key_debug, &bytes(key));
        }
    }
}
