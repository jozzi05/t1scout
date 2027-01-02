//! Failed authentication attempts: counted in memory per client address and kind, written to the audit log
//! as one row per group once per [`WINDOW`] (ADR 0003).
//!
//! A failed request only updates a counter: [`FailedAuthRecorder`] holds no database handle, so the request
//! path cannot write. The flush task owns the writes: one transaction per window, none when nothing failed.
//!
//! The window also remembers which client addresses were already warned about a disabled credential source,
//! so that warning is logged once per source and address per window.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::future::Future;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::Extension;
use axum::extract::State;
use axum::response::Response;
use sqlx::SqlitePool;
use t1scout_core::audit::{AuthFailureGroup, AuthFailureKind, insert_auth_failures};
use t1scout_core::clock::Clock;
use t1scout_core::time::EpochMillis;
use t1scout_nightscout::legacy::Flag;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::{Instant, MissedTickBehavior, interval_at, timeout};

use super::reject::DeniedMarker;
use crate::AppState;
use crate::client_ip::ResolvedClientIp;

/// Length of one aggregation window, and the flush period.
pub(crate) const WINDOW: Duration = Duration::from_secs(15 * 60);
/// Groups with a client address kept per window. Attempts from further addresses are counted together,
/// in at most one more group per kind.
pub(crate) const MAX_GROUPS: usize = 256;
/// How long shutdown waits for the last flush.
pub const FLUSH_ON_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(1);

type GroupKey = (Option<IpAddr>, AuthFailureKind);

/// Invariant: `first_at <= last_at`, also when the wall clock steps back inside a window.
struct Counts {
    count: u32,
    first_at: EpochMillis,
    last_at: EpochMillis,
}

struct Window {
    groups: HashMap<GroupKey, Counts>,
    /// Keys in `groups` that have an address; never above [`MAX_GROUPS`].
    with_ip: usize,
    /// Disabled credential sources already warned about, per client address. At most [`MAX_GROUPS`] keys,
    /// then one overflow key (no address) per source.
    warned: HashSet<(Option<IpAddr>, Flag)>,
}

impl Window {
    fn new() -> Self {
        Self {
            groups: HashMap::with_capacity(MAX_GROUPS + 3),
            with_ip: 0,
            warned: HashSet::new(),
        }
    }
}

struct Inner {
    clock: Clock,
    window: Mutex<Window>,
}

/// Counts failed attempts in memory. Holds no database handle: the request path cannot write.
#[derive(Clone)]
pub(crate) struct FailedAuthRecorder(Arc<Inner>);

impl fmt::Debug for FailedAuthRecorder {
    /// Never prints the counters: their keys are client addresses.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FailedAuthRecorder").finish_non_exhaustive()
    }
}

impl FailedAuthRecorder {
    pub(crate) fn new(clock: Clock) -> Self {
        Self(Arc::new(Inner {
            clock,
            window: Mutex::new(Window::new()),
        }))
    }

    /// The window holds plain numbers and sets of keys, so a panic while the lock was held leaves nothing
    /// to repair.
    fn lock(&self) -> std::sync::MutexGuard<'_, Window> {
        self.0.window.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Count one failed attempt. One lock and one map update: never awaits, never does I/O, never logs.
    /// `ip` is `None` only when the request did not pass the client-IP layer.
    pub(crate) fn record(&self, ip: Option<IpAddr>, kind: AuthFailureKind) {
        let ip = ip.map(group_address);
        let mut window = self.lock();
        // Read under the lock, so two requests cannot store their times out of order.
        let now = self.0.clock.now();
        let Window {
            groups, with_ip, ..
        } = &mut *window;
        let is_new_address = ip.is_some() && !groups.contains_key(&(ip, kind));
        let ip = if is_new_address && *with_ip >= MAX_GROUPS {
            None
        } else {
            ip
        };
        match groups.entry((ip, kind)) {
            Entry::Occupied(mut group) => {
                let counts = group.get_mut();
                counts.count = counts.count.saturating_add(1);
                counts.first_at = counts.first_at.min(now);
                counts.last_at = counts.last_at.max(now);
            }
            Entry::Vacant(group) => {
                group.insert(Counts {
                    count: 1,
                    first_at: now,
                    last_at: now,
                });
                if ip.is_some() {
                    *with_ip += 1;
                }
            }
        }
    }

    /// Whether this is the first request in the window from `ip` (grouped as in [`record`](Self::record))
    /// with a credential through the disabled `source`. Once [`MAX_GROUPS`] keys are kept, further addresses
    /// share one key per source. One lock and one set insert: never awaits, never does I/O, never logs.
    pub(crate) fn first_disabled_source(&self, ip: Option<IpAddr>, source: Flag) -> bool {
        let key = (ip.map(group_address), source);
        let mut window = self.lock();
        let warned = &mut window.warned;
        if warned.len() >= MAX_GROUPS && !warned.contains(&key) {
            warned.insert((None, source))
        } else {
            warned.insert(key)
        }
    }

    /// Start a new window and return the groups of the old one, in no particular order.
    pub(crate) fn drain(&self) -> Vec<AuthFailureGroup> {
        let old = std::mem::replace(&mut *self.lock(), Window::new());
        old.groups
            .into_iter()
            .map(|((client_ip, kind), counts)| AuthFailureGroup {
                client_ip,
                kind,
                count: counts.count,
                first_at: counts.first_at,
                last_at: counts.last_at,
            })
            .collect()
    }

    pub(crate) fn now(&self) -> EpochMillis {
        self.0.clock.now()
    }

    #[cfg(test)]
    pub(crate) fn group_count(&self) -> usize {
        self.lock().groups.len()
    }

    #[cfg(test)]
    pub(crate) fn warned_count(&self) -> usize {
        self.lock().warned.len()
    }
}

/// The address a client is grouped by: an IPv4 address as it is, an IPv6 address as its /64 network
/// address, so a host that rotates addresses inside its /64 stays one group.
fn group_address(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(_) => ip,
        IpAddr::V6(v6) => IpAddr::V6(Ipv6Addr::from_bits(v6.to_bits() & (u128::MAX << 64))),
    }
}

/// Whether the window ran out of groups, so some addresses were counted together.
fn was_full(groups: &[AuthFailureGroup]) -> bool {
    groups.len() > MAX_GROUPS
        && groups.iter().filter(|g| g.client_ip.is_some()).count() >= MAX_GROUPS
}

/// Every [`WINDOW`], and once more when `stop` resolves or its sender is dropped, drain the recorder and
/// hand the groups to `write`. A window without failed attempts writes nothing. Generic over `write` so the
/// timing is tested under paused time without a database.
async fn run_flush<F, Fut>(
    recorder: FailedAuthRecorder,
    mut stop: oneshot::Receiver<()>,
    mut write: F,
) where
    F: FnMut(Vec<AuthFailureGroup>, EpochMillis) -> Fut,
    Fut: Future<Output = ()>,
{
    let mut ticks = interval_at(Instant::now() + WINDOW, WINDOW);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        let stopping = tokio::select! {
            _ = ticks.tick() => false,
            _ = &mut stop => true,
        };
        let groups = recorder.drain();
        if !groups.is_empty() {
            if was_full(&groups) {
                tracing::warn!(
                    max_groups = MAX_GROUPS,
                    "failed-authentication groups were full, further addresses were counted together"
                );
            }
            write(groups, recorder.now()).await;
        }
        if stopping {
            return;
        }
    }
}

/// Write one window. A failed write is logged and the window is dropped: keeping it would let memory
/// grow for as long as the database stays unavailable.
async fn write_groups(pool: SqlitePool, groups: Vec<AuthFailureGroup>, at: EpochMillis) {
    if let Err(err) = insert_auth_failures(&pool, at, &groups).await {
        let attempts: u64 = groups.iter().map(|g| u64::from(g.count)).sum();
        let source = std::error::Error::source(&err).map(ToString::to_string);
        tracing::error!(
            error = %err,
            source = source.as_deref().unwrap_or(""),
            groups = groups.len(),
            attempts,
            "failed-authentication audit entries were not written"
        );
    }
}

/// The running flush task. Dropping it also ends the task after a last flush, without waiting for it.
pub struct FailureFlush {
    stop: oneshot::Sender<()>,
    join: JoinHandle<()>,
}

/// Start the task that writes `state`'s failed-authentication counters to the audit log.
pub fn spawn_failure_flush(state: &AppState) -> FailureFlush {
    let (stop, stopped) = oneshot::channel();
    let pool = state.store.pool().clone();
    let join = tokio::spawn(run_flush(
        state.auth_failures.clone(),
        stopped,
        move |groups, at| write_groups(pool.clone(), groups, at),
    ));
    FailureFlush { stop, join }
}

impl FailureFlush {
    /// Write the open window and end the task, waiting at most `wait`. Call it after the server stopped
    /// and before the database closes.
    pub async fn finish(self, wait: Duration) {
        let Self { stop, mut join } = self;
        // A send error means the task already ended; the join below reports why.
        stop.send(()).ok();
        match timeout(wait, &mut join).await {
            Ok(Ok(())) => {}
            Ok(Err(err)) => {
                tracing::error!(error = %err, "failed-authentication flush task failed");
            }
            Err(_) => {
                join.abort();
                // Only waits for the abort to land; the task's outcome no longer matters.
                join.await.ok();
                tracing::warn!(
                    wait_ms = wait.as_millis(),
                    "last failed-authentication flush did not finish in time, its entries are lost"
                );
            }
        }
    }
}

/// Response hook: count a v1 permission denial (401 without a bad credential) for the client address.
pub(crate) async fn count_denied(
    State(state): State<AppState>,
    ip: Option<Extension<ResolvedClientIp>>,
    response: Response,
) -> Response {
    if response.extensions().get::<DeniedMarker>().is_some() {
        state.auth_failures.record(
            ip.map(|Extension(ResolvedClientIp(ip))| ip),
            AuthFailureKind::Denied,
        );
    }
    response
}

#[cfg(test)]
mod tests;
