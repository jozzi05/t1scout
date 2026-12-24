//! In-memory legacy-flag state backed by `ns_legacy_flags`. The cache is two atomic loads per
//! check; the table holds only switches the user changed.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use sqlx::SqlitePool;
use t1scout_core::time::EpochMillis;

use super::catalogue::{Flag, Group, Switch};

/// Who made a change. 1–256 chars, no control characters, checked here. Replaced by #161's actor
/// type when that lands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actor(String);

impl Actor {
    pub fn new(s: impl Into<String>) -> Result<Self, InvalidActor> {
        let s = s.into();
        let n = s.chars().count();
        if n == 0 || n > 256 || s.chars().any(char::is_control) {
            return Err(InvalidActor);
        }
        Ok(Self(s))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the actor reference must be 1 to 256 characters with no control characters")]
pub struct InvalidActor;

/// Result of [`LegacyFlags::set`]. `old == new` means nothing was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change {
    pub switch: Switch,
    pub old: bool,
    pub new: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum LegacyFlagsError {
    #[error("cannot read the legacy flags")]
    Load {
        #[source]
        source: sqlx::Error,
    },
    #[error("cannot change a legacy flag")]
    Write {
        #[source]
        source: sqlx::Error,
    },
}

/// Loaded legacy switches. Cheap to clone; the binary keeps one in application state.
#[derive(Debug, Clone)]
pub struct LegacyFlags(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    pool: SqlitePool,
    groups: [AtomicBool; Group::ALL.len()],
    flags: [AtomicBool; Flag::ALL.len()],
    // Held across the DB calls of `set` on purpose: set() is admin-only (#173), so it is rare and
    // never on a request path; serialising the transaction with its cache store keeps DB order ==
    // cache order. No request path takes this lock.
    writer: tokio::sync::Mutex<()>,
}

/// Effective stored values (row, else catalogue default). Arrays follow [`Group::ALL`] / [`Flag::ALL`].
struct Snapshot {
    groups: [bool; Group::ALL.len()],
    flags: [bool; Flag::ALL.len()],
}

impl Snapshot {
    fn from_defaults() -> Self {
        Self {
            groups: Group::ALL.map(Group::default),
            flags: Flag::ALL.map(|flag| flag.info().default),
        }
    }

    fn is_enabled(&self, switch: Switch) -> bool {
        match switch {
            Switch::Group(group) => self.groups.get(group.index()).copied().unwrap_or(false),
            Switch::Flag(flag) => self.flags.get(flag.index()).copied().unwrap_or(false),
        }
    }

    fn is_served(&self, flag: Flag) -> bool {
        self.is_enabled(Switch::Group(flag.group())) && self.is_enabled(Switch::Flag(flag))
    }

    fn set_switch(&mut self, switch: Switch, enabled: bool) {
        match switch {
            Switch::Group(group) => {
                if let Some(slot) = self.groups.get_mut(group.index()) {
                    *slot = enabled;
                }
            }
            Switch::Flag(flag) => {
                if let Some(slot) = self.flags.get_mut(flag.index()) {
                    *slot = enabled;
                }
            }
        }
    }
}

/// Apply stored rows on top of catalogue defaults. Unknown ids are returned, never served.
fn snapshot_from_rows(rows: impl IntoIterator<Item = (String, bool)>) -> (Snapshot, Vec<String>) {
    let mut snapshot = Snapshot::from_defaults();
    let mut unknown = Vec::new();
    for (id, enabled) in rows {
        match Switch::from_id(&id) {
            Some(switch) => snapshot.set_switch(switch, enabled),
            None => unknown.push(id),
        }
    }
    (snapshot, unknown)
}

fn atomics_from_snapshot(
    snapshot: &Snapshot,
) -> (
    [AtomicBool; Group::ALL.len()],
    [AtomicBool; Flag::ALL.len()],
) {
    (
        std::array::from_fn(|i| AtomicBool::new(snapshot.groups.get(i).copied().unwrap_or(false))),
        std::array::from_fn(|i| AtomicBool::new(snapshot.flags.get(i).copied().unwrap_or(false))),
    )
}

impl LegacyFlags {
    /// Load every row of `ns_legacy_flags`. Unknown ids are logged and ignored. A query error fails
    /// the load; there is no silent fallback to defaults.
    pub async fn load(pool: SqlitePool) -> Result<Self, LegacyFlagsError> {
        let rows: Vec<(String, i64)> = sqlx::query_as("SELECT id, enabled FROM ns_legacy_flags")
            .fetch_all(&pool)
            .await
            .map_err(|source| LegacyFlagsError::Load { source })?;
        let rows = rows.into_iter().map(|(id, enabled)| (id, enabled == 1));
        let (snapshot, unknown) = snapshot_from_rows(rows);
        for id in &unknown {
            tracing::warn!(flag_id = ?id, "ignoring unknown legacy flag");
        }
        let served: Vec<&'static str> = Flag::ALL
            .into_iter()
            .filter(|flag| snapshot.is_served(*flag))
            .map(|flag| flag.info().id)
            .collect();
        tracing::info!(served = ?served, "legacy flags loaded");
        let (groups, flags) = atomics_from_snapshot(&snapshot);
        Ok(Self(Arc::new(Inner {
            pool,
            groups,
            flags,
            writer: tokio::sync::Mutex::new(()),
        })))
    }

    /// The stored value (row, else default). The UI shows this even while the group is off.
    pub fn is_enabled(&self, switch: Switch) -> bool {
        match switch {
            Switch::Group(group) => self
                .0
                .groups
                .get(group.index())
                .map(|slot| slot.load(Ordering::Relaxed))
                .unwrap_or(false),
            Switch::Flag(flag) => self
                .0
                .flags
                .get(flag.index())
                .map(|slot| slot.load(Ordering::Relaxed))
                .unwrap_or(false),
        }
    }

    /// Served only when the flag's group and the flag itself are on. An index miss is off.
    pub fn is_served(&self, flag: Flag) -> bool {
        self.is_enabled(Switch::Group(flag.group())) && self.is_enabled(Switch::Flag(flag))
    }

    /// Persist a change. Setting the current value writes no row. The cache is updated only after
    /// commit. Not cancel-safe between commit and the cache store; the next set() of the same
    /// switch re-syncs the cache. Not reachable from HTTP until #173, which waits for the #161
    /// audit entry.
    pub async fn set(
        &self,
        switch: Switch,
        enabled: bool,
        actor: &Actor,
        at: EpochMillis,
    ) -> Result<Change, LegacyFlagsError> {
        let _guard = self.0.writer.lock().await;
        let mut tx = self
            .0
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|source| LegacyFlagsError::Write { source })?;

        let stored: Option<i64> =
            sqlx::query_scalar("SELECT enabled FROM ns_legacy_flags WHERE id = ?1")
                .bind(switch.id())
                .fetch_optional(&mut *tx)
                .await
                .map_err(|source| LegacyFlagsError::Write { source })?;
        let old = stored
            .map(|value| value == 1)
            .unwrap_or_else(|| switch.default());
        if old == enabled {
            tx.rollback()
                .await
                .map_err(|source| LegacyFlagsError::Write { source })?;
            self.store(switch, old);
            return Ok(Change {
                switch,
                old,
                new: enabled,
            });
        }

        sqlx::query(
            "INSERT INTO ns_legacy_flags (id, enabled, changed_at, changed_by) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET enabled = excluded.enabled, changed_at = excluded.changed_at, changed_by = excluded.changed_by",
        )
        .bind(switch.id())
        .bind(if enabled { 1_i64 } else { 0_i64 })
        .bind(at.get())
        .bind(actor.as_str())
        .execute(&mut *tx)
        .await
        .map_err(|source| LegacyFlagsError::Write { source })?;

        // #161: record the audit entry in this transaction (actor, `at`, switch id, old → new).

        tx.commit()
            .await
            .map_err(|source| LegacyFlagsError::Write { source })?;

        self.store(switch, enabled);
        tracing::info!(
            flag_id = switch.id(),
            old,
            new = enabled,
            "legacy flag changed"
        );
        Ok(Change {
            switch,
            old,
            new: enabled,
        })
    }

    fn store(&self, switch: Switch, value: bool) {
        match switch {
            Switch::Group(group) => {
                if let Some(slot) = self.0.groups.get(group.index()) {
                    slot.store(value, Ordering::Relaxed);
                }
            }
            Switch::Flag(flag) => {
                if let Some(slot) = self.0.flags.get(flag.index()) {
                    slot.store(value, Ordering::Relaxed);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn served_from_rows(rows: &[(&str, bool)], flag: Flag) -> bool {
        let owned = rows
            .iter()
            .map(|(id, enabled)| ((*id).to_string(), *enabled));
        let (snapshot, _) = snapshot_from_rows(owned);
        snapshot.is_served(flag)
    }

    #[test]
    fn fresh_snapshot_serves_only_defaults() {
        let (snapshot, unknown) = snapshot_from_rows([]);
        assert!(unknown.is_empty());
        for flag in Flag::ALL {
            let expect = flag.group().default() && flag.info().default;
            assert_eq!(
                snapshot.is_served(flag),
                expect,
                "{} served state",
                flag.info().id
            );
        }
        assert!(!snapshot.is_served(Flag::ApiSecretHeader));
        assert!(!snapshot.is_served(Flag::ApiSecretQuery));
        assert!(
            Flag::ALL.into_iter().all(|flag| !snapshot.is_served(flag)),
            "no flag is served while the token-exchange default is off"
        );
    }

    #[test]
    fn group_toggle_keeps_endpoint_values() {
        let (mut snapshot, _) = snapshot_from_rows([
            ("v1".to_string(), false),
            ("v1.entries.read".to_string(), true),
        ]);
        assert!(!snapshot.is_served(Flag::V1EntriesRead));
        assert!(snapshot.is_enabled(Switch::Flag(Flag::V1EntriesRead)));
        snapshot.set_switch(Switch::Group(Group::V1), true);
        assert!(snapshot.is_served(Flag::V1EntriesRead));
        assert!(snapshot.is_enabled(Switch::Flag(Flag::V1EntriesRead)));
    }

    #[test]
    fn unknown_ids_are_ignored_and_reported() {
        let (snapshot, unknown) = snapshot_from_rows([
            ("v9.future".to_string(), true),
            ("v1.entries.read".to_string(), true),
        ]);
        assert_eq!(unknown, vec!["v9.future".to_string()]);
        assert!(snapshot.is_enabled(Switch::Flag(Flag::V1EntriesRead)));
        assert!(!snapshot.is_enabled(Switch::Group(Group::V1)));
        for flag in Flag::ALL {
            if flag != Flag::V1EntriesRead {
                assert_eq!(
                    snapshot.is_enabled(Switch::Flag(flag)),
                    flag.info().default,
                    "{} should stay at its default",
                    flag.info().id
                );
            }
        }
        for group in Group::ALL {
            assert_eq!(snapshot.is_enabled(Switch::Group(group)), group.default());
        }
        assert!(!snapshot.is_served(Flag::V1EntriesRead));
    }

    mod v1_entries_read {
        use super::*;

        #[test]
        fn served_needs_group_and_flag_off_off() {
            assert!(!served_from_rows(
                &[("v1", false), ("v1.entries.read", false)],
                Flag::V1EntriesRead
            ));
        }

        #[test]
        fn served_needs_group_and_flag_off_on() {
            assert!(!served_from_rows(
                &[("v1", false), ("v1.entries.read", true)],
                Flag::V1EntriesRead
            ));
        }

        #[test]
        fn served_needs_group_and_flag_on_off() {
            assert!(!served_from_rows(
                &[("v1", true), ("v1.entries.read", false)],
                Flag::V1EntriesRead
            ));
        }

        #[test]
        fn served_needs_group_and_flag_on_on() {
            assert!(served_from_rows(
                &[("v1", true), ("v1.entries.read", true)],
                Flag::V1EntriesRead
            ));
        }
    }

    mod v2_authorization_request {
        use super::*;

        #[test]
        fn served_needs_group_and_flag_off_off() {
            assert!(!served_from_rows(
                &[("v2", false), ("v2.authorization.request", false)],
                Flag::V2AuthorizationRequest
            ));
        }

        #[test]
        fn served_needs_group_and_flag_off_on() {
            assert!(!served_from_rows(
                &[("v2", false), ("v2.authorization.request", true)],
                Flag::V2AuthorizationRequest
            ));
        }

        #[test]
        fn served_needs_group_and_flag_on_off() {
            assert!(!served_from_rows(
                &[("v2", true), ("v2.authorization.request", false)],
                Flag::V2AuthorizationRequest
            ));
        }

        #[test]
        fn served_needs_group_and_flag_on_on() {
            assert!(served_from_rows(
                &[("v2", true), ("v2.authorization.request", true)],
                Flag::V2AuthorizationRequest
            ));
        }
    }
}
