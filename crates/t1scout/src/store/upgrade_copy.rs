//! Copy of the database before pending migrations change it (ADR 0006, amendment "copy before migrations";
//! owner steps in docs/deploy/docker.md, "Upgrades and going back").
//!
//! The copy is SQLite's own snapshot (`VACUUM INTO`), written under a temporary `.partial` name, checked, then
//! renamed. Copies are named `<file>.before-upgrade-schema-<version>-<UTC time>`; the version is the highest
//! migration the database had.
//!
//! Each migration file commits on its own, so a failed upgrade can leave a half-upgraded database. The server never
//! serves one, so the copy made before the upgrade stays exact and a retry makes none: every copy can be opened by
//! the previous version. `PRAGMA user_version` holds the number of migrations at the last complete upgrade (0: not
//! recorded yet); another count means half-upgraded.

use std::collections::HashSet;
use std::fmt;
use std::fs::Permissions;
use std::io;
use std::path::{Path, PathBuf};

use sqlx::migrate::{AppliedMigration, Migrate, Migrator};
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{AssertSqlSafe, Connection, SqliteConnection};
use t1scout_core::time::EpochMillis;

use super::StoreError;

/// Copies kept after a successful upgrade.
const KEEP_COPIES: usize = 2;
/// A start refuses to make another copy once this many exist: earlier upgrade attempts failed, and each retry
/// would add a full copy of the database.
const MAX_COPIES: usize = 5;
const COPY_MARK: &str = ".before-upgrade-schema-";
const PARTIAL: &str = ".partial";
const PARTIAL_JOURNAL: &str = ".partial-journal";
const TIME_FORMAT: &str = "%Y%m%dT%H%M%S%.3fZ";
const MIB: u64 = 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum CopyError {
    #[error("the path '{}' is not valid UTF-8", path.display())]
    Path { path: PathBuf },
    #[error("the start time {ms} ms is out of range")]
    Time { ms: i64 },
    #[error("cannot create '{}'", path.display())]
    Create {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("cannot record the schema state in the database")]
    Marker(#[source] sqlx::Error),
    #[error("SQLite could not write the copy")]
    Vacuum(#[source] sqlx::Error),
    #[error("cannot flush the copy to disk")]
    Sync(#[source] io::Error),
    #[error("cannot read the copy to check it")]
    CheckRead(#[source] sqlx::Error),
    #[error("the copy failed its check: {reason}")]
    Check { reason: String },
    #[error("cannot give the copy its final name")]
    Rename(#[source] io::Error),
}

/// Where the database from before the upgrade is.
#[derive(Debug)]
pub enum UpgradeCopy {
    /// Copied at this start.
    Made { copy: PathBuf, schema: i64 },
    /// An earlier start left the upgrade unfinished; the copy made then, if it is still there.
    Earlier(Option<PathBuf>),
}

impl UpgradeCopy {
    fn path(&self) -> Option<&Path> {
        match self {
            Self::Made { copy, .. } => Some(copy),
            Self::Earlier(copy) => copy.as_deref(),
        }
    }
}

impl fmt::Display for UpgradeCopy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Made { copy, schema } => write!(
                f,
                "; the database before the upgrade (schema {schema}) is in '{}'",
                copy.display()
            )?,
            Self::Earlier(Some(copy)) => write!(
                f,
                "; an earlier start left this upgrade unfinished, the database before it is in '{}'",
                copy.display()
            )?,
            Self::Earlier(None) => {
                return f.write_str(
                    "; an earlier start left this upgrade unfinished, and no copy from before it was found",
                );
            }
        }
        f.write_str("; see 'Going back after a failed upgrade' in docs/deploy/docker.md")
    }
}

/// Paths quoted and joined for an error message.
pub(crate) fn list(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|path| format!("'{}'", path.display()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Writes a checked copy of the database `conn` belongs to at `dest`, with `permissions`. The copy must hold
/// exactly the migrations `expected`. Nothing is left under `dest` or its temporary name when this fails.
pub(crate) async fn copy_database(
    conn: &mut SqliteConnection,
    dest: &Path,
    permissions: Permissions,
    expected: &[AppliedMigration],
) -> Result<(), CopyError> {
    let partial = with_suffix(dest, PARTIAL);
    let target = partial.to_str().ok_or_else(|| CopyError::Path {
        path: partial.clone(),
    })?;
    create_owner_only(&partial).await?;
    let result = async {
        tokio::fs::set_permissions(&partial, permissions)
            .await
            .map_err(|source| CopyError::Create {
                path: partial.clone(),
                source,
            })?;
        sqlx::query("VACUUM INTO ?1")
            .bind(target)
            .execute(&mut *conn)
            .await
            .map_err(CopyError::Vacuum)?;
        tokio::fs::File::open(&partial)
            .await
            .map_err(CopyError::Sync)?
            .sync_all()
            .await
            .map_err(CopyError::Sync)?;
        check_copy(&partial, expected).await?;
        tokio::fs::rename(&partial, dest)
            .await
            .map_err(CopyError::Rename)?;
        if let Err(source) = sync_dir(dest).await {
            remove_quietly(dest).await;
            return Err(CopyError::Sync(source));
        }
        Ok(())
    }
    .await;
    if result.is_err() {
        remove_quietly(&partial).await;
        remove_quietly(&with_suffix(dest, PARTIAL_JOURNAL)).await;
    }
    result
}

/// Before the migrator runs: copy the database when migrations are pending and it already holds a schema.
/// `Ok(None)` when no copy was needed.
pub(super) async fn before_migrations(
    conn: &mut SqliteConnection,
    path: &Path,
    migrator: &Migrator,
    now: EpochMillis,
) -> Result<Option<UpgradeCopy>, StoreError> {
    let migrate_error = |source| StoreError::Migrate {
        path: path.to_path_buf(),
        before: None,
        source,
    };
    conn.ensure_migrations_table(&migrator.table_name)
        .await
        .map_err(migrate_error)?;
    let applied = conn
        .list_applied_migrations(&migrator.table_name)
        .await
        .map_err(migrate_error)?;
    let Some(schema) = needs_copy(&applied, migrator) else {
        return Ok(None);
    };
    let open_error = |source| StoreError::Open {
        path: path.to_path_buf(),
        source,
    };
    let marker = read_marker(conn).await.map_err(open_error)?;
    let (dir, file_name) = split(path)?;
    if marker != 0 && marker != count(&applied) {
        let copy = copy_with_marker(&dir, &file_name, marker).await?;
        match &copy {
            Some(copy) => {
                tracing::info!(copy = %copy.display(), "continuing an unfinished upgrade; this copy is from before it");
            }
            None => {
                tracing::warn!("continuing an unfinished upgrade; no copy from before it was found")
            }
        }
        return Ok(Some(UpgradeCopy::Earlier(copy)));
    }

    let metadata = tokio::fs::metadata(path)
        .await
        .map_err(|source| open_error(source.into()))?;
    let wal = tokio::fs::metadata(with_suffix(path, "-wal"))
        .await
        .map_or(0, |wal| wal.len());
    let needed_mib = (metadata.len() + wal).div_ceil(MIB);
    let copy_error = |copy: &Path, source| StoreError::Copy {
        path: path.to_path_buf(),
        copy: copy.to_path_buf(),
        needed_mib,
        source,
    };

    remove_leftovers(&dir, &file_name).await?;
    let earlier = list_copies(&dir, &file_name).await?;
    if earlier.len() >= MAX_COPIES {
        return Err(StoreError::TooManyCopies { copies: earlier });
    }
    let name = copy_name(&file_name, now, schema).map_err(|source| copy_error(&dir, source))?;
    let dest = dir.join(name);

    if marker == 0 {
        write_marker(conn, count(&applied))
            .await
            .map_err(|source| copy_error(&dest, CopyError::Marker(source)))?;
    }
    tracing::info!(database = %path.display(), copy = %dest.display(), "copying the database before upgrading");
    copy_database(conn, &dest, metadata.permissions(), &applied)
        .await
        .map_err(|source| copy_error(&dest, source))?;
    tracing::info!(copy = %dest.display(), "copied the database before upgrading");
    Ok(Some(UpgradeCopy::Made { copy: dest, schema }))
}

/// After the migrator ran: record that the database is whole. The start must fail when this does, or the next upgrade
/// would take the database for a half-upgraded one and skip its copy.
pub(super) async fn mark_complete(
    conn: &mut SqliteConnection,
    migrator: &Migrator,
) -> Result<(), sqlx::Error> {
    let applied = conn
        .list_applied_migrations(&migrator.table_name)
        .await
        .map_err(|err| sqlx::Error::Migrate(Box::new(err)))?;
    if read_marker(conn).await? != count(&applied) {
        write_marker(conn, count(&applied)).await?;
    }
    Ok(())
}

async fn read_marker(conn: &mut SqliteConnection) -> Result<i32, sqlx::Error> {
    sqlx::query_scalar("PRAGMA user_version")
        .fetch_one(conn)
        .await
}

/// PRAGMA takes no bound parameters; the only value in the text is an integer.
async fn write_marker(conn: &mut SqliteConnection, applied: i32) -> Result<(), sqlx::Error> {
    sqlx::query(AssertSqlSafe(format!("PRAGMA user_version = {applied}")))
        .execute(conn)
        .await
        .map(drop)
}

fn count(applied: &[AppliedMigration]) -> i32 {
    i32::try_from(applied.len()).unwrap_or(i32::MAX)
}

/// After a successful upgrade: keep the copy from before it and the newest other ones, [`KEEP_COPIES`] in all. The
/// first is kept by name: after going back more than one version, older copies can have a higher schema. Failures are
/// logged, never fatal.
pub(super) async fn prune(path: &Path, upgrade: &UpgradeCopy) {
    let Some(before) = upgrade.path() else {
        tracing::warn!(
            "found no copy from before the finished upgrade; no old database copies removed"
        );
        return;
    };
    let Ok((dir, file_name)) = split(path) else {
        return;
    };
    let mut copies = match list_copies(&dir, &file_name).await {
        Ok(copies) => copies,
        Err(err) => {
            tracing::warn!(error = %err, "cannot list the database copies to remove old ones");
            return;
        }
    };
    copies.retain(|copy| copy != before);
    let extra = (copies.len() + 1).saturating_sub(KEEP_COPIES);
    for old in copies.iter().take(extra) {
        match tokio::fs::remove_file(old).await {
            Ok(()) => tracing::info!(copy = %old.display(), "removed an old database copy"),
            Err(err) => {
                tracing::warn!(copy = %old.display(), error = %err, "cannot remove an old database copy");
            }
        }
    }
}

/// The schema version to name the copy after, when a copy is needed: something is applied, every applied
/// version is known (a newer database is refused by the migrator, nothing changes) and an up migration is pending.
fn needs_copy(applied: &[AppliedMigration], migrator: &Migrator) -> Option<i64> {
    let schema = applied.iter().map(|m| m.version).max()?;
    if applied.iter().any(|m| !migrator.version_exists(m.version)) {
        return None;
    }
    let applied: HashSet<i64> = applied.iter().map(|m| m.version).collect();
    migrator
        .iter()
        .any(|m| !m.migration_type.is_down_migration() && !applied.contains(&m.version))
        .then_some(schema)
}

fn copy_name(file_name: &str, now: EpochMillis, schema: i64) -> Result<String, CopyError> {
    let time = jiff::Timestamp::from_millisecond(now.get())
        .map_err(|_| CopyError::Time { ms: now.get() })?
        .strftime(TIME_FORMAT);
    Ok(format!("{file_name}{COPY_MARK}{schema}-{time}"))
}

/// The ordering key (schema, time) of a copy's file name; `None` for any other file, including leftovers.
fn parse_copy<'a>(file_name: &str, name: &'a str) -> Option<(i64, &'a str)> {
    let rest = name.strip_prefix(file_name)?.strip_prefix(COPY_MARK)?;
    let (schema, time) = rest.split_once('-')?;
    if schema.is_empty() || !schema.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    jiff::civil::DateTime::strptime(TIME_FORMAT, time).ok()?;
    Some((schema.parse().ok()?, time))
}

/// Upgrade copies next to the database, oldest first.
async fn list_copies(dir: &Path, file_name: &str) -> Result<Vec<PathBuf>, StoreError> {
    let copies = scan_copies(dir, file_name).await?;
    Ok(copies.into_iter().map(|(_, _, path)| path).collect())
}

/// The newest copy made when `marker` migrations were applied: the database from before an unfinished upgrade.
async fn copy_with_marker(
    dir: &Path,
    file_name: &str,
    marker: i32,
) -> Result<Option<PathBuf>, StoreError> {
    let mut copies = scan_copies(dir, file_name).await?;
    copies.sort_by(|(_, a, _), (_, b, _)| b.cmp(a));
    for (_, _, copy) in copies {
        match copy_marker(&copy).await {
            Ok(found) if found == marker => return Ok(Some(copy)),
            Ok(_) => {}
            Err(err) => {
                tracing::warn!(copy = %copy.display(), error = %err, "cannot read a database copy");
            }
        }
    }
    Ok(None)
}

async fn copy_marker(copy: &Path) -> Result<i32, sqlx::Error> {
    let mut conn = SqliteConnection::connect_with(&copy_options(copy)).await?;
    let marker = read_marker(&mut conn).await;
    conn.close().await?;
    marker
}

/// (schema, time, path) of every copy, sorted.
async fn scan_copies(
    dir: &Path,
    file_name: &str,
) -> Result<Vec<(i64, String, PathBuf)>, StoreError> {
    let mut copies = Vec::new();
    for name in file_names(dir).await? {
        if let Some((schema, time)) = parse_copy(file_name, &name) {
            copies.push((schema, time.to_owned(), dir.join(&name)));
        }
    }
    copies.sort();
    Ok(copies)
}

/// Removes what a copy killed half-way left behind: it is never a valid copy, and only this process opens the
/// database.
async fn remove_leftovers(dir: &Path, file_name: &str) -> Result<(), StoreError> {
    let prefix = format!("{file_name}{COPY_MARK}");
    for name in file_names(dir).await? {
        if name.starts_with(&prefix) && (name.ends_with(PARTIAL) || name.ends_with(PARTIAL_JOURNAL))
        {
            remove_quietly(&dir.join(name)).await;
        }
    }
    Ok(())
}

async fn file_names(dir: &Path) -> Result<Vec<String>, StoreError> {
    let list_error = |source| StoreError::ListCopies {
        dir: dir.to_path_buf(),
        source,
    };
    let mut entries = tokio::fs::read_dir(dir).await.map_err(list_error)?;
    let mut names = Vec::new();
    while let Some(entry) = entries.next_entry().await.map_err(list_error)? {
        if let Ok(name) = entry.file_name().into_string() {
            names.push(name);
        }
    }
    Ok(names)
}

/// Reads a copy without creating `-wal`/`-shm` next to it.
fn copy_options(copy: &Path) -> SqliteConnectOptions {
    SqliteConnectOptions::new()
        .filename(copy)
        .read_only(true)
        .immutable(true)
}

/// Runs `integrity_check` on the copy and compares its migrations.
async fn check_copy(copy: &Path, expected: &[AppliedMigration]) -> Result<(), CopyError> {
    let mut conn = SqliteConnection::connect_with(&copy_options(copy))
        .await
        .map_err(CopyError::CheckRead)?;
    let result = async {
        let integrity: Vec<String> = sqlx::query_scalar("PRAGMA integrity_check")
            .fetch_all(&mut conn)
            .await
            .map_err(CopyError::CheckRead)?;
        if integrity != ["ok"] {
            return Err(CopyError::Check {
                reason: format!("integrity_check reported {}", integrity.join("; ")),
            });
        }
        let table = Migrator::DEFAULT.table_name;
        let applied =
            conn.list_applied_migrations(&table)
                .await
                .map_err(|err| CopyError::Check {
                    reason: format!("cannot list its migrations: {err}"),
                })?;
        if key(&applied) != key(expected) {
            return Err(CopyError::Check {
                reason: "its migrations differ from the database's".to_owned(),
            });
        }
        Ok(())
    }
    .await;
    if let Err(err) = conn.close().await {
        tracing::warn!(error = %err, "cannot close the checked copy");
    }
    result
}

fn key(applied: &[AppliedMigration]) -> Vec<(i64, &[u8])> {
    applied.iter().map(|m| (m.version, &*m.checksum)).collect()
}

async fn create_owner_only(path: &Path) -> Result<(), CopyError> {
    let mut options = tokio::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    options
        .open(path)
        .await
        .map(drop)
        .map_err(|source| CopyError::Create {
            path: path.to_path_buf(),
            source,
        })
}

#[cfg(unix)]
async fn sync_dir(file: &Path) -> io::Result<()> {
    match file.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => {
            tokio::fs::File::open(dir).await?.sync_all().await
        }
        _ => tokio::fs::File::open(".").await?.sync_all().await,
    }
}

#[cfg(not(unix))]
async fn sync_dir(_file: &Path) -> io::Result<()> {
    Ok(())
}

async fn remove_quietly(path: &Path) {
    match tokio::fs::remove_file(path).await {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => {
            tracing::warn!(path = %path.display(), error = %err, "cannot remove a partial database copy")
        }
    }
}

/// The directory (`.` for a bare file name) and the UTF-8 file name of the database.
fn split(path: &Path) -> Result<(PathBuf, String), StoreError> {
    let not_utf8 = || StoreError::Copy {
        path: path.to_path_buf(),
        copy: path.to_path_buf(),
        needed_mib: 0,
        source: CopyError::Path {
            path: path.to_path_buf(),
        },
    };
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(not_utf8)?
        .to_owned();
    let dir = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.to_path_buf(),
        _ => PathBuf::from("."),
    };
    Ok((dir, file_name))
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

#[cfg(test)]
#[path = "upgrade_copy_tests.rs"]
mod tests;
