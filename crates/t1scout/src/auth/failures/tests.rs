//! The recorder and the flush loop. Window timing runs under paused time with a channel instead of the
//! database; tests that write use real time.
#![allow(
    clippy::expect_used,
    reason = "helpers outside #[test] fns; a failed expectation fails the test"
)]

use std::net::Ipv4Addr;
use std::sync::mpsc;

use t1scout_core::clock::DriftWarner;
use t1scout_core::test_db::{self, capture_logs_with};
use tempfile::TempDir;
use tracing_subscriber::EnvFilter;

use super::*;
use crate::auth::{ApiSecretState, test_mac};
use crate::config::DATABASE_FILE_NAME;
use crate::store::Store;

const T: i64 = 1_768_464_000_000;
const FULL_WARNING: &str = "failed-authentication groups were full";

fn at(offset: i64) -> EpochMillis {
    EpochMillis::new(T + offset)
}

fn recorder() -> (FailedAuthRecorder, Clock) {
    let clock = Clock::fixed(at(0));
    (FailedAuthRecorder::new(clock.clone()), clock)
}

/// The `n`-th test address: distinct IPv4 addresses.
fn v4(n: u32) -> IpAddr {
    IpAddr::V4(Ipv4Addr::from_bits(0x0a00_0000 + n))
}

/// An address in the `n`-th test /64.
fn v6(n: u32, host: u64) -> IpAddr {
    IpAddr::V6(Ipv6Addr::from_bits(
        (0x2001_0db8_u128 << 96) | (u128::from(n) << 64) | u128::from(host),
    ))
}

fn group(
    ip: Option<IpAddr>,
    kind: AuthFailureKind,
    count: u32,
    first_at: EpochMillis,
    last_at: EpochMillis,
) -> AuthFailureGroup {
    AuthFailureGroup {
        client_ip: ip,
        kind,
        count,
        first_at,
        last_at,
    }
}

/// Groups in a stable order: `drain` returns them in map order.
fn sorted(mut groups: Vec<AuthFailureGroup>) -> Vec<AuthFailureGroup> {
    groups.sort_by_key(|g| (g.client_ip, g.kind.as_str()));
    groups
}

#[test]
fn repeated_failures_from_one_ip_merge_into_one_group() {
    let (recorder, clock) = recorder();
    for step in 0..5 {
        clock.set(at(step * 1000));
        recorder.record(Some(v4(1)), AuthFailureKind::ApiSecret);
    }
    assert_eq!(
        recorder.drain(),
        [group(
            Some(v4(1)),
            AuthFailureKind::ApiSecret,
            5,
            at(0),
            at(4000)
        )]
    );
}

#[test]
fn kinds_from_one_ip_are_separate_groups() {
    let (recorder, _) = recorder();
    recorder.record(Some(v4(1)), AuthFailureKind::ApiSecret);
    recorder.record(Some(v4(1)), AuthFailureKind::Token);
    recorder.record(Some(v4(1)), AuthFailureKind::Denied);
    assert_eq!(
        sorted(recorder.drain()),
        [
            group(Some(v4(1)), AuthFailureKind::ApiSecret, 1, at(0), at(0)),
            group(Some(v4(1)), AuthFailureKind::Denied, 1, at(0), at(0)),
            group(Some(v4(1)), AuthFailureKind::Token, 1, at(0), at(0)),
        ]
    );
}

#[test]
fn drain_starts_a_new_window() {
    let (recorder, clock) = recorder();
    for _ in 0..3 {
        recorder.record(Some(v4(1)), AuthFailureKind::Token);
    }
    assert_eq!(recorder.drain().len(), 1);
    clock.set(at(5000));
    recorder.record(Some(v4(1)), AuthFailureKind::Token);
    recorder.record(Some(v4(1)), AuthFailureKind::Token);
    assert_eq!(
        recorder.drain(),
        [group(
            Some(v4(1)),
            AuthFailureKind::Token,
            2,
            at(5000),
            at(5000)
        )]
    );
    assert_eq!(recorder.drain(), []);
}

#[test]
fn memory_is_capped_and_extra_addresses_go_to_overflow() {
    let (recorder, _) = recorder();
    for n in 0..5_000 {
        recorder.record(Some(v4(n)), AuthFailureKind::ApiSecret);
        recorder.record(Some(v6(n, 1)), AuthFailureKind::ApiSecret);
        assert!(recorder.group_count() <= MAX_GROUPS + 3);
    }
    let groups = recorder.drain();
    let with_ip = groups.iter().filter(|g| g.client_ip.is_some()).count();
    assert_eq!(with_ip, MAX_GROUPS);
    let overflow: Vec<_> = groups.iter().filter(|g| g.client_ip.is_none()).collect();
    assert_eq!(overflow.len(), 1);
    assert_eq!(overflow[0].kind, AuthFailureKind::ApiSecret);
    assert_eq!(overflow[0].count, 10_000 - 256);
    // Nothing is dropped: every attempt is in some group.
    assert_eq!(
        groups.iter().map(|g| u64::from(g.count)).sum::<u64>(),
        10_000
    );
}

#[test]
fn each_kind_has_its_own_overflow_group() {
    let (recorder, _) = recorder();
    for n in 0..300 {
        recorder.record(Some(v4(n)), AuthFailureKind::ApiSecret);
    }
    recorder.record(Some(v4(1000)), AuthFailureKind::Token);
    recorder.record(Some(v4(1001)), AuthFailureKind::Denied);
    assert_eq!(recorder.group_count(), MAX_GROUPS + 3);
    let overflow = sorted(
        recorder
            .drain()
            .into_iter()
            .filter(|g| g.client_ip.is_none())
            .collect(),
    );
    assert_eq!(
        overflow,
        [
            group(None, AuthFailureKind::ApiSecret, 44, at(0), at(0)),
            group(None, AuthFailureKind::Denied, 1, at(0), at(0)),
            group(None, AuthFailureKind::Token, 1, at(0), at(0)),
        ]
    );
}

#[test]
fn ipv6_addresses_in_one_64_are_one_group() {
    let (recorder, _) = recorder();
    for host in 1..=1000 {
        recorder.record(Some(v6(7, host)), AuthFailureKind::Token);
    }
    recorder.record(Some(v6(8, 1)), AuthFailureKind::Token);
    recorder.record(Some(v4(1)), AuthFailureKind::Token);
    assert_eq!(
        sorted(recorder.drain()),
        [
            group(Some(v4(1)), AuthFailureKind::Token, 1, at(0), at(0)),
            group(Some(v6(7, 0)), AuthFailureKind::Token, 1000, at(0), at(0)),
            group(Some(v6(8, 0)), AuthFailureKind::Token, 1, at(0), at(0)),
        ]
    );
}

#[test]
fn known_address_keeps_its_group_at_the_cap() {
    let (recorder, _) = recorder();
    for n in 0..300 {
        recorder.record(Some(v4(n)), AuthFailureKind::ApiSecret);
    }
    recorder.record(Some(v4(0)), AuthFailureKind::ApiSecret);
    let groups = recorder.drain();
    let first = groups
        .iter()
        .find(|g| g.client_ip == Some(v4(0)))
        .expect("first address");
    assert_eq!(first.count, 2);
    let overflow = groups
        .iter()
        .find(|g| g.client_ip.is_none())
        .expect("overflow");
    assert_eq!(overflow.count, 44);
}

#[test]
fn unknown_client_ip_is_counted_without_an_address() {
    let (recorder, _) = recorder();
    recorder.record(None, AuthFailureKind::Token);
    assert_eq!(
        recorder.drain(),
        [group(None, AuthFailureKind::Token, 1, at(0), at(0))]
    );
}

#[test]
fn clock_moving_backwards_keeps_a_valid_group() {
    let (recorder, clock) = recorder();
    clock.set(EpochMillis::new(1000));
    recorder.record(Some(v4(1)), AuthFailureKind::ApiSecret);
    clock.set(EpochMillis::new(500));
    recorder.record(Some(v4(1)), AuthFailureKind::ApiSecret);
    assert_eq!(
        recorder.drain(),
        [group(
            Some(v4(1)),
            AuthFailureKind::ApiSecret,
            2,
            EpochMillis::new(500),
            EpochMillis::new(1000)
        )]
    );
}

#[test]
fn debug_output_has_no_address() {
    let (recorder, _) = recorder();
    recorder.record(Some(v4(1)), AuthFailureKind::Token);
    assert_eq!(format!("{recorder:?}"), "FailedAuthRecorder { .. }");
}

// --- the flush loop, under paused time ---

struct Loop {
    recorder: FailedAuthRecorder,
    clock: Clock,
    stop: Option<oneshot::Sender<()>>,
    join: JoinHandle<()>,
    written: mpsc::Receiver<(Vec<AuthFailureGroup>, EpochMillis)>,
}

/// Let the flush task run until it waits again.
async fn settle() {
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
}

async fn advance(by: Duration) {
    tokio::time::advance(by).await;
    settle().await;
}

impl Loop {
    /// Spawns `run_flush` and lets it create its timer before the test moves the clock.
    async fn start() -> Self {
        let (recorder, clock) = recorder();
        let (stop, stopped) = oneshot::channel();
        let (tx, written) = mpsc::channel();
        let join = tokio::spawn(run_flush(recorder.clone(), stopped, move |groups, at| {
            tx.send((groups, at)).expect("test receiver");
            std::future::ready(())
        }));
        settle().await;
        Self {
            recorder,
            clock,
            stop: Some(stop),
            join,
            written,
        }
    }

    fn batches(&self) -> Vec<Vec<AuthFailureGroup>> {
        self.written.try_iter().map(|(groups, _)| groups).collect()
    }
}

#[tokio::test(start_paused = true)]
async fn flush_writes_once_per_window() {
    let flush = Loop::start().await;
    for _ in 0..3 {
        flush.recorder.record(Some(v4(1)), AuthFailureKind::Token);
    }
    advance(WINDOW - Duration::from_millis(1)).await;
    assert_eq!(flush.batches(), Vec::<Vec<AuthFailureGroup>>::new());

    flush.clock.set(at(900_000));
    advance(Duration::from_millis(1)).await;
    let (groups, written_at) = flush.written.try_recv().expect("one batch");
    assert_eq!(
        groups,
        [group(Some(v4(1)), AuthFailureKind::Token, 3, at(0), at(0))]
    );
    // The row's `at` is the flush time, not the time of an attempt.
    assert_eq!(written_at, at(900_000));
    assert!(flush.written.try_recv().is_err());
}

#[tokio::test(start_paused = true)]
async fn repeated_failures_across_two_windows_give_one_entry_per_window() {
    let flush = Loop::start().await;
    for _ in 0..2 {
        flush
            .recorder
            .record(Some(v4(1)), AuthFailureKind::ApiSecret);
    }
    advance(WINDOW).await;
    for _ in 0..4 {
        flush
            .recorder
            .record(Some(v4(1)), AuthFailureKind::ApiSecret);
    }
    advance(WINDOW).await;
    assert_eq!(
        flush.batches(),
        [
            [group(
                Some(v4(1)),
                AuthFailureKind::ApiSecret,
                2,
                at(0),
                at(0)
            )],
            [group(
                Some(v4(1)),
                AuthFailureKind::ApiSecret,
                4,
                at(0),
                at(0)
            )],
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn idle_window_writes_nothing() {
    let flush = Loop::start().await;
    advance(WINDOW).await;
    advance(WINDOW).await;
    advance(WINDOW).await;
    assert_eq!(flush.batches(), Vec::<Vec<AuthFailureGroup>>::new());
    assert!(!flush.join.is_finished());
}

#[tokio::test(start_paused = true)]
async fn stop_flushes_the_open_window_and_ends() {
    let mut flush = Loop::start().await;
    flush.recorder.record(Some(v4(1)), AuthFailureKind::Denied);
    flush
        .stop
        .take()
        .expect("stop")
        .send(())
        .expect("task is running");
    (&mut flush.join).await.expect("task ends");
    assert_eq!(
        flush.batches(),
        [[group(Some(v4(1)), AuthFailureKind::Denied, 1, at(0), at(0))]]
    );
}

#[tokio::test(start_paused = true)]
async fn dropped_stop_sender_flushes_and_ends() {
    let mut flush = Loop::start().await;
    flush.recorder.record(Some(v4(1)), AuthFailureKind::Token);
    drop(flush.stop.take());
    (&mut flush.join).await.expect("task ends");
    assert_eq!(
        flush.batches(),
        [[group(Some(v4(1)), AuthFailureKind::Token, 1, at(0), at(0))]]
    );
}

#[tokio::test(start_paused = true)]
async fn flush_of_a_full_window_warns_once_without_an_address() {
    let (logs, _guard) = capture_logs_with(EnvFilter::new("trace"));
    let flush = Loop::start().await;
    for n in 0..u32::try_from(MAX_GROUPS + 5).expect("small") {
        flush
            .recorder
            .record(Some(v4(n)), AuthFailureKind::ApiSecret);
    }
    // Recording logs nothing, also when the groups are full.
    assert_eq!(logs.text(), "");

    advance(WINDOW).await;
    let text = logs.text();
    assert_eq!(text.matches(FULL_WARNING).count(), 1, "{text}");
    assert!(text.contains("WARN"), "{text}");
    assert!(!text.contains("10.0."), "{text}");

    // A window below the cap does not warn.
    flush
        .recorder
        .record(Some(v4(1)), AuthFailureKind::ApiSecret);
    advance(WINDOW).await;
    assert_eq!(flush.batches().len(), 2);
    assert_eq!(logs.text().matches(FULL_WARNING).count(), 1);
}

#[tokio::test(start_paused = true)]
async fn finish_gives_up_on_a_write_that_does_not_end() {
    let (logs, _guard) = capture_logs_with(EnvFilter::new("warn"));
    let (recorder, _) = recorder();
    recorder.record(Some(v4(1)), AuthFailureKind::Token);
    let (stop, stopped) = oneshot::channel();
    let join = tokio::spawn(run_flush(recorder, stopped, |_, _| {
        std::future::pending::<()>()
    }));
    FailureFlush { stop, join }
        .finish(FLUSH_ON_SHUTDOWN_TIMEOUT)
        .await;
    let text = logs.text();
    assert!(text.contains("did not finish in time"), "{text}");
    assert!(!text.contains("10.0."), "{text}");
}

// --- writes, real time ---

async fn audit_rows(pool: &SqlitePool) -> Vec<(Option<String>, String, i64)> {
    sqlx::query_as(
        "SELECT client_ip, target, count FROM audit_log WHERE action = 'auth_failed' ORDER BY client_ip",
    )
    .fetch_all(pool)
    .await
    .expect("audit rows")
}

#[tokio::test]
async fn failed_write_logs_totals_and_drops_the_batch() {
    let (logs, _guard) = capture_logs_with(EnvFilter::new("trace"));
    let groups = vec![
        group(Some(v4(1)), AuthFailureKind::ApiSecret, 4, at(0), at(10)),
        group(Some(v4(2)), AuthFailureKind::Token, 3, at(0), at(10)),
    ];
    let closed = test_db::open().await;
    closed.pool.close().await;
    write_groups(closed.pool.clone(), groups.clone(), at(20)).await;
    let text = logs.text();
    assert!(text.contains("ERROR"), "{text}");
    assert!(
        text.contains("failed-authentication audit entries were not written"),
        "{text}"
    );
    assert!(text.contains("groups=2"), "{text}");
    assert!(text.contains("attempts=7"), "{text}");
    assert!(!text.contains("10.0."), "{text}");

    // The next window is written as usual.
    let db = test_db::open().await;
    write_groups(db.pool.clone(), groups, at(20)).await;
    assert_eq!(
        audit_rows(&db.pool).await,
        [
            (Some("10.0.0.1".to_owned()), "api_secret".to_owned(), 4),
            (Some("10.0.0.2".to_owned()), "token".to_owned(), 3),
        ]
    );
    db.close().await;
}

#[tokio::test]
async fn finish_writes_the_last_window() {
    let dir = TempDir::new().expect("temp dir");
    let store = Store::open(&dir.path().join(DATABASE_FILE_NAME))
        .await
        .expect("store");
    let state = AppState::load(
        store.clone(),
        test_mac(1),
        ApiSecretState::none(),
        Arc::new(DriftWarner::new()),
    )
    .await
    .expect("state");
    let flush = spawn_failure_flush(&state);
    state
        .auth_failures
        .record(Some(v4(1)), AuthFailureKind::ApiSecret);
    state
        .auth_failures
        .record(Some(v4(1)), AuthFailureKind::ApiSecret);

    // A generous wait: the time limit has its own test, under paused time.
    flush.finish(Duration::from_secs(30)).await;

    assert_eq!(
        audit_rows(store.pool()).await,
        [(Some("10.0.0.1".to_owned()), "api_secret".to_owned(), 2)]
    );
    store.close().await;
}

const HEADER: Flag = Flag::ApiSecretHeader;
const QUERY: Flag = Flag::ApiSecretQuery;

#[test]
fn disabled_source_is_first_once_per_address_source_and_window() {
    let (recorder, _) = recorder();
    assert!(recorder.first_disabled_source(Some(v4(1)), HEADER));
    assert!(!recorder.first_disabled_source(Some(v4(1)), HEADER));
    assert!(recorder.first_disabled_source(Some(v4(1)), QUERY));
    assert!(recorder.first_disabled_source(Some(v4(2)), HEADER));
    assert!(recorder.first_disabled_source(None, HEADER));
    assert!(!recorder.first_disabled_source(None, HEADER));
    // The warned set never reaches the audit log, and the next window starts empty.
    assert_eq!(recorder.drain(), []);
    assert_eq!(recorder.warned_count(), 0);
    assert!(recorder.first_disabled_source(Some(v4(1)), HEADER));
}

#[test]
fn disabled_source_groups_ipv6_by_64() {
    let (recorder, _) = recorder();
    assert!(recorder.first_disabled_source(Some(v6(7, 1)), HEADER));
    assert!(!recorder.first_disabled_source(Some(v6(7, 2)), HEADER));
    assert!(recorder.first_disabled_source(Some(v6(8, 1)), HEADER));
}

#[test]
fn disabled_source_keys_are_capped_with_one_overflow_key_per_source() {
    let (recorder, _) = recorder();
    for n in 0..u32::try_from(MAX_GROUPS).expect("small") {
        assert!(recorder.first_disabled_source(Some(v4(n)), HEADER));
    }
    assert!(recorder.first_disabled_source(Some(v4(1000)), HEADER));
    for n in 1001..1010 {
        assert!(!recorder.first_disabled_source(Some(v4(n)), HEADER));
    }
    assert!(recorder.first_disabled_source(Some(v4(2000)), QUERY));
    assert!(!recorder.first_disabled_source(Some(v4(2001)), QUERY));
    // An address kept before the cap still has its own key.
    assert!(!recorder.first_disabled_source(Some(v4(0)), HEADER));
    assert_eq!(recorder.warned_count(), MAX_GROUPS + 2);
}
