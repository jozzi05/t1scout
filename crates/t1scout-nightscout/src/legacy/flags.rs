//! In-memory legacy-flag state backed by `ns_legacy_flags`. The cache is one `RwLock` of the
//! in-memory snapshot: reads take the read lock, and the cache updates only after a successful
//! commit (or the no-op re-sync). The table holds only switches the user changed.

use std::sync::{Arc, RwLock};

use sqlx::SqlitePool;
use t1scout_core::audit::{Actor, AuditContext};
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::db::WriteTx;
use t1scout_core::time::EpochMillis;

use super::catalogue::{Flag, Group, Switch};

/// `ns_legacy_flags.changed_by`: `actor_kind`, or `token:<32 hex>` for a token actor.
fn changed_by(actor: Actor) -> String {
    match actor {
        Actor::Token(id) => {
            let mut out = String::from("token:");
            out.push_str(&id.as_uuid().simple().to_string());
            out
        }
        Actor::System | Actor::ApiSecret | Actor::Anonymous => actor.as_str().to_owned(),
    }
}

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
    /// The spawned change task panicked or the runtime shut down.
    #[error("legacy flag change task did not finish")]
    Join(#[source] tokio::task::JoinError),
}

/// Loaded legacy switches. Cheap to clone; the binary keeps one in application state.
#[derive(Debug, Clone)]
pub struct LegacyFlags(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    pool: SqlitePool,
    feed: ChangeFeed,
    cache: RwLock<Snapshot>,
    // Serialises same-switch `set`s (and a real `set` racing a no-op re-sync of that switch) so
    // commit order equals cache order. Admin-only and rare; never taken on a request path.
    // SQLite `BEGIN IMMEDIATE` already serialises these transactions, so the mutex costs no
    // throughput. Held across the database awaits of `set` on purpose.
    writer: tokio::sync::Mutex<()>,
    #[cfg(test)]
    pause: std::sync::OnceLock<Arc<Pause>>,
}

/// Test handshake: pause the spawned `set` body after a successful commit, before the cache update.
#[cfg(test)]
#[derive(Debug)]
struct Pause {
    reached: tokio::sync::Notify,
    resume: tokio::sync::Notify,
}

/// Effective stored values (row, else catalogue default). Arrays follow [`Group::ALL`] / [`Flag::ALL`].
#[derive(Debug, PartialEq, Eq)]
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

    /// Target state for an operator list: catalogue defaults, then each listed flag and its group on.
    fn from_listed(listed: &[Flag]) -> Self {
        let mut snapshot = Self::from_defaults();
        for flag in listed {
            snapshot.set_switch(Switch::Group(flag.group()), true);
            snapshot.set_switch(Switch::Flag(*flag), true);
        }
        snapshot
    }

    fn served_ids(&self) -> Vec<&'static str> {
        Flag::ALL
            .into_iter()
            .filter(|flag| self.is_served(*flag))
            .map(|flag| flag.info().id)
            .collect()
    }

    fn is_enabled(&self, switch: Switch) -> bool {
        match switch {
            Switch::Group(group) => group_slot(group).and_then(|i| self.groups.get(i)),
            Switch::Flag(flag) => flag_slot(flag).and_then(|i| self.flags.get(i)),
        }
        .copied()
        .unwrap_or(false)
    }

    fn is_served(&self, flag: Flag) -> bool {
        self.is_enabled(Switch::Group(flag.group())) && self.is_enabled(Switch::Flag(flag))
    }

    fn set_switch(&mut self, switch: Switch, enabled: bool) {
        let slot = match switch {
            Switch::Group(group) => group_slot(group).and_then(|i| self.groups.get_mut(i)),
            Switch::Flag(flag) => flag_slot(flag).and_then(|i| self.flags.get_mut(i)),
        };
        if let Some(slot) = slot {
            *slot = enabled;
        }
    }
}

/// Slot of `group` in `Snapshot::groups`; `Group::ALL` is the only ordering source.
fn group_slot(group: Group) -> Option<usize> {
    Group::ALL.iter().position(|g| *g == group)
}

/// Slot of `flag` in `Snapshot::flags`; `Flag::ALL` is the only ordering source.
fn flag_slot(flag: Flag) -> Option<usize> {
    Flag::ALL.iter().position(|f| *f == flag)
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

fn write_error(switch: Switch, source: sqlx::Error) -> LegacyFlagsError {
    tracing::error!(
        flag_id = switch.id(),
        error = %source,
        "legacy flag change failed"
    );
    LegacyFlagsError::Write { source }
}

impl Inner {
    fn cache_read(&self) -> std::sync::RwLockReadGuard<'_, Snapshot> {
        self.cache
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn cache_write(&self) -> std::sync::RwLockWriteGuard<'_, Snapshot> {
        self.cache
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl LegacyFlags {
    /// Load every row of `ns_legacy_flags`. Unknown ids are logged and ignored. A query error fails
    /// the load; there is no silent fallback to defaults. The caller logs [`Self::served_ids`] once
    /// the startup changes are applied, so the log names what is actually served.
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
        Ok(Self(Arc::new(Inner {
            pool,
            feed: ChangeFeed::new(),
            cache: RwLock::new(snapshot),
            writer: tokio::sync::Mutex::new(()),
            #[cfg(test)]
            pause: std::sync::OnceLock::new(),
        })))
    }

    /// The stored value (row, else default). The UI shows this even while the group is off.
    pub fn is_enabled(&self, switch: Switch) -> bool {
        self.0.cache_read().is_enabled(switch)
    }

    /// Ids of the flags served now, in catalogue order, read through one cache guard.
    pub fn served_ids(&self) -> Vec<&'static str> {
        self.0.cache_read().served_ids()
    }

    /// Served only when the flag's group and the flag itself are on. Both bits are read through
    /// one cache guard.
    pub fn is_served(&self, flag: Flag) -> bool {
        self.0.cache_read().is_served(flag)
    }

    /// Persist a change. Setting the current value writes no row. The cache is updated only after
    /// commit (or the no-op re-sync); a failed write leaves the cache unchanged.
    ///
    /// The body runs in a spawned task so caller cancellation cannot separate commit from the
    /// cache update. The task is owned through the awaited [`tokio::task::JoinHandle`] and
    /// detaches only if the caller is cancelled. On runtime shutdown it is dropped together with
    /// the cache. Not reachable from HTTP until #173; at startup [`Self::apply_listed`] calls it.
    pub async fn set(
        &self,
        switch: Switch,
        enabled: bool,
        ctx: AuditContext,
        at: EpochMillis,
    ) -> Result<Change, LegacyFlagsError> {
        let this = self.clone();
        tokio::spawn(async move { this.set_body(switch, enabled, ctx, at).await })
            .await
            .map_err(LegacyFlagsError::Join)?
    }

    /// Bring stored state to the operator's list (see `docs/api/legacy-flags.md`, "Setting
    /// switches at startup"): listed flags and their groups on, every other switch at its default.
    /// Calls [`Self::set`] for each switch whose cached value differs from the target: one
    /// transaction and one audit entry per changed switch. Every change to off is applied before
    /// any change to on, so a failure part-way never stores more access than the old or the new
    /// list allows. Within each pass the order is `Switch::all()`. Returns the changes made.
    pub async fn apply_listed(
        &self,
        listed: &[Flag],
        ctx: AuditContext,
        at: EpochMillis,
    ) -> Result<Vec<Change>, LegacyFlagsError> {
        let target = Snapshot::from_listed(listed);
        let differing: Vec<(Switch, bool)> = {
            let cache = self.0.cache_read();
            Switch::all()
                .map(|switch| (switch, target.is_enabled(switch)))
                .filter(|(switch, enabled)| cache.is_enabled(*switch) != *enabled)
                .collect()
        };
        let closing = differing.iter().filter(|(_, enabled)| !*enabled);
        let opening = differing.iter().filter(|(_, enabled)| *enabled);
        let mut changes = Vec::with_capacity(differing.len());
        for (switch, enabled) in closing.chain(opening) {
            let change = self.set(*switch, *enabled, ctx, at).await?;
            if change.old != change.new {
                changes.push(change);
            }
        }
        Ok(changes)
    }

    async fn set_body(
        &self,
        switch: Switch,
        enabled: bool,
        ctx: AuditContext,
        at: EpochMillis,
    ) -> Result<Change, LegacyFlagsError> {
        let _guard = self.0.writer.lock().await;
        let mut tx = WriteTx::begin(&self.0.pool, self.0.feed.clone(), ctx, at)
            .await
            .map_err(|source| write_error(switch, source))?;

        let stored: Option<i64> =
            sqlx::query_scalar("SELECT enabled FROM ns_legacy_flags WHERE id = ?1")
                .bind(switch.id())
                .fetch_optional(&mut *tx)
                .await
                .map_err(|source| write_error(switch, source))?;
        let old = stored
            .map(|value| value == 1)
            .unwrap_or_else(|| switch.default());
        if old == enabled {
            tx.rollback()
                .await
                .map_err(|source| write_error(switch, source))?;
            // Cache update while `writer` is still held, so a later `writer.lock().await` is a
            // correct "body finished" barrier (the update has already run).
            self.0.cache_write().set_switch(switch, old);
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
        .bind(changed_by(ctx.actor))
        .execute(&mut *tx)
        .await
        .map_err(|source| write_error(switch, source))?;

        tx.set_legacy_flag_audit(switch.id());

        tx.commit()
            .await
            .map_err(|err| write_error(switch, err.into_sqlx_error()))?;

        #[cfg(test)]
        self.pause_after_commit().await;

        // Cache update while `writer` is still held, so a later `writer.lock().await` is a
        // correct "body finished" barrier (the update has already run).
        self.0.cache_write().set_switch(switch, enabled);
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

    #[cfg(test)]
    async fn pause_after_commit(&self) {
        if let Some(pause) = self.0.pause.get() {
            let pause = Arc::clone(pause);
            pause.reached.notify_one();
            pause.resume.notified().await;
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

    #[test]
    fn slot_lookup_round_trips_each_switch() {
        for switch in Switch::all() {
            let mut snapshot = Snapshot::from_defaults();
            let flipped = !switch.default();
            snapshot.set_switch(switch, flipped);
            for other in Switch::all() {
                let expect = if other == switch {
                    flipped
                } else {
                    other.default()
                };
                assert_eq!(
                    snapshot.is_enabled(other),
                    expect,
                    "{} after setting {}",
                    other.id(),
                    switch.id()
                );
            }
        }
    }

    /// Every switch not in `on` is at its catalogue default.
    fn assert_others_at_default(snapshot: &Snapshot, on: &[Switch]) {
        for switch in Switch::all().filter(|switch| !on.contains(switch)) {
            assert_eq!(
                snapshot.is_enabled(switch),
                switch.default(),
                "{} should stay at its default",
                switch.id()
            );
        }
    }

    #[test]
    fn listed_flag_turns_its_group_on() {
        let snapshot = Snapshot::from_listed(&[Flag::V1EntriesRead]);
        assert!(snapshot.is_enabled(Switch::Group(Group::V1)));
        assert!(snapshot.is_enabled(Switch::Flag(Flag::V1EntriesRead)));
        assert!(snapshot.is_served(Flag::V1EntriesRead));
        assert_others_at_default(
            &snapshot,
            &[Switch::Group(Group::V1), Switch::Flag(Flag::V1EntriesRead)],
        );
    }

    #[test]
    fn listed_flags_of_two_groups_turn_both_groups_on() {
        let snapshot = Snapshot::from_listed(&[Flag::V1EntriesWrite, Flag::ApiSecretHeader]);
        let on = [
            Switch::Group(Group::V1),
            Switch::Group(Group::ApiSecret),
            Switch::Flag(Flag::V1EntriesWrite),
            Switch::Flag(Flag::ApiSecretHeader),
        ];
        for switch in on {
            assert!(snapshot.is_enabled(switch), "{} should be on", switch.id());
        }
        assert!(snapshot.is_served(Flag::V1EntriesWrite));
        assert!(snapshot.is_served(Flag::ApiSecretHeader));
        assert!(!snapshot.is_served(Flag::ApiSecretQuery));
        assert_others_at_default(&snapshot, &on);
    }

    #[test]
    fn empty_list_is_the_defaults() {
        assert_eq!(Snapshot::from_listed(&[]), Snapshot::from_defaults());
    }

    #[test]
    fn duplicate_ids_are_harmless() {
        assert_eq!(
            Snapshot::from_listed(&[Flag::V1EntriesRead, Flag::V1EntriesRead]),
            Snapshot::from_listed(&[Flag::V1EntriesRead])
        );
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

    const AT: EpochMillis = EpochMillis::new(1_768_464_000_000);

    fn actor() -> AuditContext {
        t1scout_core::audit::test_audit_context()
    }

    fn install_pause(flags: &LegacyFlags) -> Arc<Pause> {
        let pause = Arc::new(Pause {
            reached: tokio::sync::Notify::new(),
            resume: tokio::sync::Notify::new(),
        });
        flags
            .0
            .pause
            .set(Arc::clone(&pause))
            .expect("pause hook is installed once per test");
        pause
    }

    fn assert_v1_entries_state(flags: &LegacyFlags, group_on: bool, served: bool) {
        assert_eq!(flags.is_enabled(Switch::Group(Group::V1)), group_on);
        assert!(flags.is_enabled(Switch::Flag(Flag::V1EntriesRead)));
        assert_eq!(flags.is_served(Flag::V1EntriesRead), served);
    }

    /// Pause after commit, before the cache update. Readers see the old complete snapshot, then
    /// the new one. This proves the cache changes only after commit; `is_served` taking one guard
    /// is what keeps a snapshot from mixing old and new bits.
    #[tokio::test]
    async fn cache_stays_old_until_commit_then_updates() {
        let db = t1scout_core::test_db::open().await;
        let flags = LegacyFlags::load(db.pool.clone())
            .await
            .expect("flags should load");
        flags
            .set(Switch::Flag(Flag::V1EntriesRead), true, actor(), AT)
            .await
            .expect("flag on should succeed");
        flags
            .set(Switch::Group(Group::V1), true, actor(), AT)
            .await
            .expect("group on should succeed");
        // The set below must take the commit path, or the pause is never reached.
        assert_v1_entries_state(&flags, true, true);

        let pause = install_pause(&flags);
        let writer = flags.clone();
        let task = tokio::spawn(async move {
            writer
                .set(Switch::Group(Group::V1), false, actor(), AT)
                .await
        });

        pause.reached.notified().await;

        let cloned = flags.clone();
        assert_v1_entries_state(&flags, true, true);
        assert_v1_entries_state(&cloned, true, true);

        pause.resume.notify_one();
        task.await
            .expect("writer task should join")
            .expect("set should succeed");

        assert_v1_entries_state(&flags, false, false);
        assert_v1_entries_state(&cloned, false, false);
        db.close().await;
    }

    #[tokio::test]
    async fn cancelled_caller_still_updates_cache_after_commit() {
        let db = t1scout_core::test_db::open().await;
        let flags = LegacyFlags::load(db.pool.clone())
            .await
            .expect("flags should load");
        assert!(
            !flags.is_enabled(Switch::Flag(Flag::V1EntriesRead)),
            "set must take the commit path, or the pause is never reached"
        );

        let pause = install_pause(&flags);
        let writer = flags.clone();
        let outer = tokio::spawn(async move {
            writer
                .set(Switch::Flag(Flag::V1EntriesRead), true, actor(), AT)
                .await
        });

        pause.reached.notified().await;
        outer.abort();
        let join = outer.await;
        assert!(
            join.expect_err("aborted caller should not finish")
                .is_cancelled(),
            "outer task should be cancelled"
        );

        pause.resume.notify_one();
        // The spawned body updates the cache while `writer` is still held, then drops the guard.
        let _finished = flags.0.writer.lock().await;
        assert!(
            flags.is_enabled(Switch::Flag(Flag::V1EntriesRead)),
            "cache should hold the committed value after the caller was cancelled"
        );

        let reloaded = LegacyFlags::load(db.pool.clone())
            .await
            .expect("flags should reload");
        assert_eq!(*flags.0.cache_read(), *reloaded.0.cache_read());
        db.close().await;
    }

    #[tokio::test]
    async fn failed_write_leaves_cache_unchanged() {
        let db = t1scout_core::test_db::open().await;
        let flags = LegacyFlags::load(db.pool.clone())
            .await
            .expect("flags should load");
        let before: Vec<(Switch, bool)> = Switch::all()
            .map(|switch| (switch, flags.is_enabled(switch)))
            .collect();
        let served_before: Vec<(Flag, bool)> = Flag::ALL
            .into_iter()
            .map(|flag| (flag, flags.is_served(flag)))
            .collect();

        sqlx::query("ALTER TABLE ns_legacy_flags RENAME TO ns_legacy_flags_gone")
            .execute(&db.pool)
            .await
            .expect("rename should succeed");

        let err = flags
            .set(Switch::Flag(Flag::V1EntriesRead), true, actor(), AT)
            .await
            .expect_err("set should fail after the table is renamed");
        assert!(
            matches!(err, LegacyFlagsError::Write { .. }),
            "expected Write, got {err:?}"
        );

        for (switch, enabled) in before {
            assert_eq!(
                flags.is_enabled(switch),
                enabled,
                "{} should keep its pre-call value",
                switch.id()
            );
        }
        for (flag, served) in served_before {
            assert_eq!(
                flags.is_served(flag),
                served,
                "{} served state should stay",
                flag.info().id
            );
        }
        db.close().await;
    }
}
