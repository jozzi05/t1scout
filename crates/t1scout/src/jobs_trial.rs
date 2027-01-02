//! Trial for #523 (never merged): apalis 1.5.0, apalis-sqlite 1.5.0 and apalis-cron 1.6.0 on our real store (our
//! migrations, the production pool), our router and `serve_with` shutdown. Every test is `#[ignore]` and prints its
//! results; run each on its own, in release mode, as `TRIAL-523.md` says:
//!
//! `cargo test --release -p t1scout --lib jobs_trial::<name> -- --ignored --exact --test-threads=1 --nocapture`
//!
//! Each test process installs one global log subscriber (first caller's filter wins), so run one test per process.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::print_stdout,
    reason = "trial measurements: a failed step should stop the run"
)]

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::str::FromStr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use apalis::prelude::*;
use apalis::layers::retry::HasherRng;
use apalis::layers::retry::backoff::{ExponentialBackoffMaker, MakeBackoff};
use apalis_cron::CronScheduler;
use jiff_cron::jiff::tz::TimeZone;

/// Ticks in UTC (`jiff` feature of apalis-cron).
type Tick = apalis_cron::Tick<TimeZone>;

fn every(expr: &str) -> CronScheduler<jiff_cron::Schedule, TimeZone> {
    CronScheduler::new(jiff_cron::Schedule::from_str(expr).unwrap()).with_timezone(TimeZone::UTC)
}
use apalis_sqlite::{Config, SqlitePool, SqliteStorage};
use axum::Router;
use axum::http::{Method, StatusCode};
use futures_util::FutureExt;
use serde_json::{Value, json};
use sqlx::Row;
use t1scout_core::auth::{Permission, PermissionSet};
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::DriftWarner;
use t1scout_core::db::{self, WriteTx};
use t1scout_core::id::IdSource;
use t1scout_core::test_db::Capture;
use t1scout_core::time::EpochMillis;
use t1scout_core::audit::test_audit_context;
use t1scout_nightscout::legacy::{Flag, Group, Switch};
use tempfile::TempDir;
use tracing_subscriber::EnvFilter;

use crate::auth::{ApiSecretState, CredentialResolver, StubTable, test_mac};
use crate::config::DATABASE_FILE_NAME;
use crate::store::Store;
use crate::v1_entries::tests::{send, token_with};
use crate::{AppState, ClientIpSource, HEADER_READ_TIMEOUT, SHUTDOWN_GRACE, serve_with};

const TOKEN: &str = "stub-trial";
const T: i64 = 1_768_464_000_000;

// ---------------------------------------------------------------- shared helpers

/// One global subscriber per test process, like `main` (`fmt` + `EnvFilter`; `try_init` also installs the `log`
/// bridge, so apalis-sqlite's `log` lines arrive here).
fn logs(filter: &str) -> &'static Capture {
    static CAPTURE: OnceLock<Capture> = OnceLock::new();
    CAPTURE.get_or_init(|| {
        let capture = Capture::default();
        tracing_subscriber::fmt()
            .with_writer(capture.clone())
            .with_env_filter(EnvFilter::new(filter))
            .with_ansi(false)
            .try_init()
            .expect("one global subscriber per test process");
        capture
    })
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64
}

fn now_s() -> i64 {
    now_ms() / 1000
}

/// Nearest-rank percentile of sorted samples.
fn pct(sorted: &[Duration], p: f64) -> Duration {
    let rank = ((p / 100.0) * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn summary(samples: &[Duration]) -> [f64; 4] {
    let mut s = samples.to_vec();
    s.sort();
    [ms(pct(&s, 50.0)), ms(pct(&s, 95.0)), ms(pct(&s, 99.0)), ms(*s.last().unwrap())]
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// Store on a temp dir (our migrations, production pool), a stub token with entries read/create, v1 entries on.
struct Env {
    dir: TempDir,
    store: Store,
    state: AppState,
}

impl Env {
    async fn open() -> Self {
        let dir = TempDir::new().unwrap();
        let store = Store::open(&dir.path().join(DATABASE_FILE_NAME)).await.unwrap();
        let ids = IdSource::sequence(T as u64, 1);
        let token = token_with(
            &store,
            &ids,
            TOKEN,
            PermissionSet::empty()
                .with(Permission::EntriesRead)
                .with(Permission::EntriesCreate),
        )
        .await;
        let state = AppState::load(
            store.clone(),
            test_mac(1),
            ApiSecretState::none(),
            Arc::new(DriftWarner::new()),
        )
        .await
        .unwrap()
        .with_auth(
            CredentialResolver::with_stubs(
                test_mac(1),
                ApiSecretState::none(),
                StubTable::new(HashMap::from([(TOKEN.to_owned(), token)]), HashMap::new()),
            ),
            None,
        );
        for switch in [
            Switch::Group(Group::V1),
            Switch::Flag(Flag::V1EntriesRead),
            Switch::Flag(Flag::V1EntriesWrite),
        ] {
            state
                .legacy_flags()
                .set(switch, true, test_audit_context(), EpochMillis::new(T))
                .await
                .unwrap();
        }
        sqlx::raw_sql(
            "CREATE TABLE trial_runs (job INTEGER, attempt INTEGER, started_ms INTEGER, ended_ms INTEGER, tick INTEGER)",
        )
        .execute(store.pool())
        .await
        .unwrap();
        Self { dir, store, state }
    }

    fn pool(&self) -> SqlitePool {
        self.store.pool().clone()
    }

    fn path(&self) -> PathBuf {
        self.dir.path().join(DATABASE_FILE_NAME)
    }

    fn app(&self) -> Router {
        crate::try_router_with(
            self.state.clone(),
            Router::new(),
            ClientIpSource::ConnectInfo,
            crate::legacy_routes,
        )
        .unwrap()
    }
}

/// `n` sgv entries ending at `end_ms`, one minute apart (unique dates, so none is a duplicate).
fn sgvs(n: usize, end_ms: i64) -> Value {
    Value::Array(
        (0..n as i64)
            .map(|i| json!({"type": "sgv", "sgv": 100 + i % 50, "date": end_ms - i * 60_000, "device": "synthetic-cgm"}))
            .collect(),
    )
}

/// One xDrip+ X2 upload round: one sgv with the fields xDrip+ sends.
fn xdrip_round(date: i64) -> Value {
    json!([{"device": "xDrip-synthetic", "date": date, "dateString": "2026-01-15T09:00:00.000+0100", "sgv": 104,
        "delta": -1.5, "direction": "Flat", "type": "sgv", "filtered": 104000, "unfiltered": 104000, "rssi": 100,
        "noise": 1, "sysTime": "2026-01-15T09:00:00.000+0100"}])
}

async fn post(app: &Router, body: &Value) -> (StatusCode, Duration) {
    let started = Instant::now();
    let response = send(
        app.clone(),
        Method::POST,
        &format!("/api/v1/entries?token={TOKEN}"),
        Some(body),
    )
    .await;
    (response.status(), started.elapsed())
}

/// 105 000 entries, as the #126 measurement: 21 Juggluco-sized POSTs of 5 000.
async fn seed(app: &Router) {
    let base = now_ms() - 400 * 86_400_000;
    for chunk in 0..21_i64 {
        let (status, _) = post(app, &sgvs(5_000, base - chunk * 5_000 * 60_000)).await;
        assert_eq!(status, StatusCode::OK);
    }
}

fn storage<T>(pool: &SqlitePool, queue: &str, heartbeat: Duration) -> SqliteStorage<T> {
    SqliteStorage::new(pool).with_config(
        Config::default()
            .queue(queue)
            .heartbeat_interval(heartbeat),
    )
}

/// The start rule of the ADR: one fixed name per queue, and before each start (also a restart inside the process)
/// mark that name as gone, so the worker takes its own orphans back at once and is not refused.
fn take_over<T: Send + Sync + 'static>(
    storage: SqliteStorage<T>,
    name: &str,
    restarts: usize,
) -> apalis_core::backend::ext::lifecycle::BeforeStart<SqliteStorage<T>, apalis_sqlite::Error> {
    let name = name.to_owned();
    storage.before_start(move |s| {
        let (pool, name) = (s.pool().clone(), name.clone());
        async move {
            if restarts > 0 {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            sqlx::query("UPDATE Workers SET last_seen = 0 WHERE id = ?1").bind(name).execute(&pool).await?;
            Ok(())
        }
    })
}

fn loadavg() -> String {
    std::fs::read_to_string("/proc/loadavg").unwrap_or_default().split(' ').take(1).collect()
}

fn task(n: u64) -> Task<Vec<u8>> {
    TaskBuilder::new(serde_json::to_vec(&n).unwrap()).build()
}

async fn enqueue(pool: &SqlitePool, queue: &str, n: u64) {
    let mut conn = pool.acquire().await.unwrap();
    apalis_sqlite::queries::push_tasks(&mut *conn, queue, &[task(n)])
        .await
        .unwrap();
}

async fn count(pool: &SqlitePool, sql: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn wait_for(pool: &SqlitePool, sql: &str, at_least: i64, limit: Duration) -> Option<Duration> {
    let started = Instant::now();
    while started.elapsed() < limit {
        if count(pool, sql).await >= at_least {
            return Some(started.elapsed());
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    None
}

async fn jobs_rows(pool: &SqlitePool) -> Vec<String> {
    sqlx::query("SELECT id, status, attempts, max_attempts, last_result, lock_by FROM Jobs ORDER BY id")
        .fetch_all(pool)
        .await
        .unwrap()
        .iter()
        .map(|r| {
            format!(
                "status={} attempts={}/{} lock_by={:?} last_result={:?}",
                r.get::<String, _>(1),
                r.get::<i64, _>(2),
                r.get::<i64, _>(3),
                r.get::<Option<String>, _>(5),
                r.get::<Option<String>, _>(4),
            )
        })
        .collect()
}

#[derive(Clone)]
struct Ctx {
    pool: SqlitePool,
    sleep: Duration,
    running: Arc<AtomicUsize>,
    max_running: Arc<AtomicUsize>,
}

impl Ctx {
    fn new(pool: SqlitePool, sleep: Duration) -> Self {
        Self {
            pool,
            sleep,
            running: Arc::default(),
            max_running: Arc::default(),
        }
    }
}

async fn record(pool: &SqlitePool, job: i64, attempt: usize, started: i64, tick: Option<i64>) {
    sqlx::query("INSERT INTO trial_runs (job, attempt, started_ms, ended_ms, tick) VALUES (?, ?, ?, ?, ?)")
        .bind(job)
        .bind(attempt as i64)
        .bind(started)
        .bind(now_ms())
        .bind(tick)
        .execute(pool)
        .await
        .unwrap();
}

/// Records its start, sleeps `ctx.sleep`, records the end as one `trial_runs` row.
async fn sleepy_job(n: u64, ctx: Data<Ctx>, attempt: Attempt) -> Result<(), BoxDynError> {
    let started = now_ms();
    sqlx::query("INSERT INTO trial_runs (job, attempt, started_ms) VALUES (?, ?, ?)")
        .bind(n as i64)
        .bind(attempt.current() as i64)
        .bind(started)
        .execute(&ctx.pool)
        .await?;
    tokio::time::sleep(ctx.sleep).await;
    Ok(())
}

async fn tick_job(tick: Tick, ctx: Data<Ctx>, attempt: Attempt) -> Result<(), BoxDynError> {
    let started = now_ms();
    let now = ctx.running.fetch_add(1, Ordering::SeqCst) + 1;
    ctx.max_running.fetch_max(now, Ordering::SeqCst);
    tokio::time::sleep(ctx.sleep).await;
    ctx.running.fetch_sub(1, Ordering::SeqCst);
    record(&ctx.pool, 0, attempt.current(), started, Some(tick.get_timestamp() as i64)).await;
    Ok(())
}

fn error_counter() -> (Arc<AtomicUsize>, impl Fn(&WorkerContext, &Event) + Send + Sync + 'static) {
    let errors = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&errors);
    (errors, move |_: &WorkerContext, event: &Event| {
        if let Event::Error(err) = event {
            seen.fetch_add(1, Ordering::SeqCst);
            println!("  worker event error: {err}");
        }
    })
}

fn stop_after(d: Duration) -> impl Future<Output = Result<(), std::io::Error>> + Send + 'static {
    async move {
        tokio::time::sleep(d).await;
        Ok(())
    }
}

// ---------------------------------------------------------------- Q1: killed during a job

const CHILD_DB: &str = "T1SCOUT_TRIAL_DB";
const CHILD_NAME: &str = "T1SCOUT_TRIAL_WORKER";
const CHILD_HEARTBEAT: &str = "T1SCOUT_TRIAL_HEARTBEAT_S";
const CHILD_RESET: &str = "T1SCOUT_TRIAL_RESET";
const CHILD_SLEEP: &str = "T1SCOUT_TRIAL_SLEEP_S";
const Q1_QUEUE: &str = "trial-q1";

/// Child process for Q1: our store, one worker, runs until killed. Started by `q1_*` tests, never by hand.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "child process of the Q1 tests"]
async fn child_worker() {
    logs("info");
    let path = PathBuf::from(std::env::var(CHILD_DB).unwrap());
    let name = std::env::var(CHILD_NAME).unwrap();
    let heartbeat = Duration::from_secs(std::env::var(CHILD_HEARTBEAT).unwrap().parse().unwrap());
    let sleep = Duration::from_secs(std::env::var(CHILD_SLEEP).unwrap().parse().unwrap());
    let store = Store::open(&path).await.unwrap();
    let pool = store.pool().clone();
    let builder = WorkerBuilder::new(name.clone());
    let every_200ms = Strategy::new().interval(Duration::from_millis(200));
    let backend = storage::<u64>(&pool, Q1_QUEUE, heartbeat);
    let result = if std::env::var_os(CHILD_RESET).is_some() {
        builder.backend(take_over(backend, &name, 0).poll_with_strategy(every_200ms)).data(Ctx::new(pool, sleep)).build(sleepy_job).run().await
    } else {
        builder.backend(backend.poll_with_strategy(every_200ms)).data(Ctx::new(pool, sleep)).build(sleepy_job).run().await
    };
    println!("child worker returned: {result:?}");
    println!("child logs:\n{}", logs("info").text());
    result.unwrap();
}

fn spawn_child(path: &Path, name: &str, case: &Q1, log: &Path) -> Child {
    let out = std::fs::File::create(log).unwrap();
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["jobs_trial::child_worker", "--exact", "--ignored", "--nocapture", "--test-threads=1"])
        .env(CHILD_DB, path)
        .env(CHILD_NAME, name)
        .env(CHILD_HEARTBEAT, case.heartbeat_s.to_string())
        .env(CHILD_SLEEP, case.sleep_s.to_string())
        .stdout(out.try_clone().unwrap())
        .stderr(out)
        .stdin(Stdio::null());
    if case.reset_at_boot {
        command.env(CHILD_RESET, "1");
    }
    command.spawn().unwrap()
}

struct Q1 {
    label: &'static str,
    new_name: bool,
    restart_after: Duration,
    heartbeat_s: u64,
    sleep_s: u64,
    kill_after_row: Duration,
    /// Start with [`take_over`].
    reset_at_boot: bool,
    /// While the server is down: `last_seen` one hour ahead (the clock was set back).
    clock_set_back: bool,
    give_up: Duration,
}

/// Whether the job ran again.
async fn q1_run(case: Q1) -> bool {
    let env = Env::open().await;
    let pool = env.pool();
    let logdir = env.dir.path().to_owned();
    enqueue(&pool, Q1_QUEUE, 1).await;
    let first = if case.new_name { "trial-boot-1" } else { "t1scout" };
    let second = if case.new_name { "trial-boot-2" } else { "t1scout" };
    let mut child = spawn_child(&env.path(), first, &case, &logdir.join("boot1.log"));
    let runs = "SELECT count(*) FROM trial_runs";
    wait_for(&pool, runs, 1, Duration::from_secs(30)).await.expect("first run");
    tokio::time::sleep(case.kill_after_row).await;
    child.kill().unwrap();
    child.wait().unwrap();
    println!("[{}] killed; Jobs before restart: {:?}", case.label, jobs_rows(&pool).await);
    if case.clock_set_back {
        sqlx::query("UPDATE Workers SET last_seen = last_seen + 3600").execute(&pool).await.unwrap();
    }
    tokio::time::sleep(case.restart_after).await;
    // Docker `restart: unless-stopped`: start again whenever the process exits.
    let restarted = Instant::now();
    let mut boots = 1;
    let mut child = spawn_child(&env.path(), second, &case, &logdir.join("boot2.log"));
    let mut rerun = None;
    let mut exits = Vec::new();
    while restarted.elapsed() < case.give_up {
        if count(&pool, runs).await >= 2 {
            rerun = Some(restarted.elapsed());
            break;
        }
        if let Some(status) = child.try_wait().unwrap() {
            exits.push(format!("{:.1}s: {status}", restarted.elapsed().as_secs_f64()));
            boots += 1;
            tokio::time::sleep(Duration::from_secs(1)).await;
            child = spawn_child(
                &env.path(),
                second,
                &case,
                &logdir.join(format!("boot{}.log", boots + 1)),
            );
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    child.kill().ok();
    child.wait().ok();
    let workers: Vec<String> = sqlx::query("SELECT id FROM Workers ORDER BY id")
        .fetch_all(&pool)
        .await
        .unwrap()
        .iter()
        .map(|r| r.get(0))
        .collect();
    println!(
        "[{}] rerun after restart: {:?}; child exits before rerun: {:?}; runs: {}; Jobs: {:?}; Workers: {:?}",
        case.label,
        rerun.map(|d| format!("{:.1}s", d.as_secs_f64())),
        exits,
        count(&pool, runs).await,
        jobs_rows(&pool).await,
        workers
    );
    let first_log = std::fs::read_to_string(logdir.join("boot3.log")).unwrap_or_default();
    if !first_log.is_empty() {
        println!("[{}] first failed restart log (tail):\n{}", case.label, tail(&first_log, 12));
    }
    rerun.is_some()
}

fn tail(text: &str, lines: usize) -> String {
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "trial #523"]
async fn q1_killed_during_job() {
    logs("info");
    for case in [
        Q1 { label: "same name, restart after 1 s, heartbeat 30 s", new_name: false, restart_after: Duration::from_secs(1), heartbeat_s: 30, sleep_s: 60, kill_after_row: Duration::from_millis(500), reset_at_boot: false, clock_set_back: false, give_up: Duration::from_secs(150) },
        Q1 { label: "same name, restart after 35 s, heartbeat 30 s", new_name: false, restart_after: Duration::from_secs(35), heartbeat_s: 30, sleep_s: 60, kill_after_row: Duration::from_millis(500), reset_at_boot: false, clock_set_back: false, give_up: Duration::from_secs(150) },
        Q1 { label: "new name per boot, restart after 1 s, heartbeat 30 s", new_name: true, restart_after: Duration::from_secs(1), heartbeat_s: 30, sleep_s: 60, kill_after_row: Duration::from_millis(500), reset_at_boot: false, clock_set_back: false, give_up: Duration::from_secs(150) },
        Q1 { label: "same name, restart after 1 s, heartbeat 5 s", new_name: false, restart_after: Duration::from_secs(1), heartbeat_s: 5, sleep_s: 60, kill_after_row: Duration::from_millis(500), reset_at_boot: false, clock_set_back: false, give_up: Duration::from_secs(150) },
        Q1 { label: "same name, restart after 1 s, heartbeat 30 s, take_over before the start", new_name: false, restart_after: Duration::from_secs(1), heartbeat_s: 30, sleep_s: 60, kill_after_row: Duration::from_millis(500), reset_at_boot: true, clock_set_back: false, give_up: Duration::from_secs(150) },
        Q1 { label: "same name, restart after 1 s, heartbeat 30 s, take_over, clock set back 1 h", new_name: false, restart_after: Duration::from_secs(1), heartbeat_s: 30, sleep_s: 60, kill_after_row: Duration::from_millis(500), reset_at_boot: true, clock_set_back: true, give_up: Duration::from_secs(150) },
    ]
    .map(|case| tokio::spawn(q1_run(case)))
    {
        case.await.unwrap();
    }
}

/// A job with `max_attempts(3)` whose process is killed every time it runs: is it ever given up?
#[tokio::test(flavor = "multi_thread")]
#[ignore = "trial #523"]
async fn q1c_job_that_always_kills_the_server() {
    logs("info");
    let env = Env::open().await;
    let pool = env.pool();
    let t = TaskBuilder::new(serde_json::to_vec(&1_u64).unwrap()).max_attempts(3).build();
    let mut conn = pool.acquire().await.unwrap();
    apalis_sqlite::queries::push_tasks(&mut *conn, Q1_QUEUE, &[t]).await.unwrap();
    drop(conn);
    let case = Q1 { label: "kill loop", new_name: false, restart_after: Duration::ZERO, heartbeat_s: 30, sleep_s: 60, kill_after_row: Duration::ZERO, reset_at_boot: true, clock_set_back: false, give_up: Duration::ZERO };
    for boot in 1..=6 {
        let mut child = spawn_child(&env.path(), "t1scout", &case, &env.dir.path().join("loop.log"));
        let ran = wait_for(&pool, "SELECT count(*) FROM trial_runs", boot, Duration::from_secs(15)).await.is_some();
        tokio::time::sleep(Duration::from_millis(500)).await;
        child.kill().unwrap();
        child.wait().unwrap();
        println!("[Q1c] start {boot}: job ran {ran}; {:?}", jobs_rows(&pool).await);
    }
    let attempts: Vec<i64> = sqlx::query_scalar("SELECT attempt FROM trial_runs ORDER BY rowid").fetch_all(&pool).await.unwrap();
    println!("[Q1c] attempt numbers the job saw: {attempts:?}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "trial #523"]
async fn q1b_killed_after_finish_before_ack() {
    logs("info");
    for kill_after_ms in [0, 50] {
        let mut again = 0;
        for _ in 0..10 {
            let reran = q1_run(Q1 {
                label: "job finished, then killed; same name, heartbeat 1 s, restart after 3 s",
                new_name: false,
                restart_after: Duration::from_secs(3),
                heartbeat_s: 1,
                sleep_s: 0,
                kill_after_row: Duration::from_millis(kill_after_ms),
                reset_at_boot: false,
                clock_set_back: false,
                give_up: Duration::from_secs(5),
            })
            .await;
            again += usize::from(reran);
        }
        println!("[Q1b] SIGKILL {kill_after_ms} ms after the finished job's row was seen: ran again in {again} of 10");
    }
}

// ---------------------------------------------------------------- Q2, Q3: schedules

async fn ticks(pool: &SqlitePool) -> Vec<i64> {
    sqlx::query_scalar("SELECT tick FROM trial_runs ORDER BY tick")
        .fetch_all(pool)
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "trial #523"]
async fn q2_off_at_scheduled_time() {
    logs("info");
    for piped in [false, true] {
        let env = Env::open().await;
        let pool = env.pool();
        let mut phases = Vec::new();
        for phase in 0..2 {
            let started = now_s();
            let schedule = every("*/2 * * * * *");
            let ctx = Ctx::new(pool.clone(), Duration::ZERO);
            let (errors, on_event) = error_counter();
            if piped {
                let backend = schedule.pipe_to(
                    storage::<Tick>(&pool, "trial-q2", Duration::from_secs(5))
                        .poll_with_strategy(Strategy::new().interval(Duration::from_millis(200))),
                );
                WorkerBuilder::new(format!("q2-{phase}"))
                    .backend(backend)
                    .data(ctx)
                    .on_event(on_event)
                    .build(tick_job)
                    .run_until(stop_after(Duration::from_secs(7)))
                    .await
                    .unwrap();
            } else {
                WorkerBuilder::new(format!("q2-{phase}"))
                    .backend(schedule)
                    .data(ctx)
                    .on_event(on_event)
                    .build(tick_job)
                    .run_until(stop_after(Duration::from_secs(7)))
                    .await
                    .unwrap();
            }
            phases.push((started, now_s(), errors.load(Ordering::SeqCst)));
            if phase == 0 {
                tokio::time::sleep(Duration::from_secs(7)).await;
            }
        }
        let t = ticks(&pool).await;
        println!(
            "[Q2 piped={piped}] phases (start s, stop s, errors): {phases:?}; ticks run: {t:?}; ticks in the gap {}..{}: {:?}",
            phases[0].1,
            phases[1].0,
            t.iter().filter(|x| **x > phases[0].1 && **x < phases[1].0).collect::<Vec<_>>()
        );
        let first_after = t.iter().find(|x| **x >= phases[1].0);
        println!("[Q2 piped={piped}] first tick after restart at {first_after:?} (restart at {})", phases[1].0);
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "trial #523"]
async fn q3_longer_than_interval() {
    logs("info");
    for (piped, limit) in [(false, None), (false, Some(1)), (true, None), (true, Some(1))] {
        let env = Env::open().await;
        let pool = env.pool();
        let ctx = Ctx::new(pool.clone(), Duration::from_millis(2_500));
        let max_running = Arc::clone(&ctx.max_running);
        let (errors, on_event) = error_counter();
        let schedule = every("* * * * * *");
        let started = now_s();
        let result = if piped {
            let backend = schedule.pipe_to(
                storage::<Tick>(&pool, "trial-q3", Duration::from_secs(5))
                    .poll_with_strategy(Strategy::new().interval(Duration::from_millis(200))),
            );
            match limit {
                Some(n) => WorkerBuilder::new("q3").backend(backend).data(ctx).on_event(on_event).concurrency(n).build(tick_job).run_until(stop_after(Duration::from_secs(12))).await,
                None => WorkerBuilder::new("q3").backend(backend).data(ctx).on_event(on_event).build(tick_job).run_until(stop_after(Duration::from_secs(12))).await,
            }
        } else {
            let backend = schedule;
            match limit {
                Some(n) => WorkerBuilder::new("q3").backend(backend).data(ctx).on_event(on_event).concurrency(n).build(tick_job).run_until(stop_after(Duration::from_secs(12))).await,
                None => WorkerBuilder::new("q3").backend(backend).data(ctx).on_event(on_event).build(tick_job).run_until(stop_after(Duration::from_secs(12))).await,
            }
        };
        let t = ticks(&pool).await;
        let queued = if piped {
            count(&pool, "SELECT count(*) FROM Jobs WHERE status IN ('Pending', 'Queued')").await
        } else {
            0
        };
        println!(
            "[Q3 piped={piped} concurrency={limit:?}] 12 s, tick every 1 s, job 2.5 s: runs finished {} (ticks {:?}), max simultaneous {}, errors {}, still queued {queued}, result {result:?}",
            t.len(),
            t.iter().map(|x| x - started).collect::<Vec<_>>(),
            max_running.load(Ordering::SeqCst),
            errors.load(Ordering::SeqCst),
        );
    }
}

// ---------------------------------------------------------------- Q4: retries used up

async fn failing_job(n: u64, ctx: Data<Ctx>, attempt: Attempt) -> Result<(), BoxDynError> {
    record(&ctx.pool, n as i64, attempt.current(), now_ms(), None).await;
    Err("synthetic failure".into())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "trial #523"]
async fn q4_retries_used_up() {
    let capture = logs("info");
    for (retry_layer, backoff) in [(true, false), (true, true), (false, false)] {
        let env = Env::open().await;
        let pool = env.pool();
        let queue = "trial-q4";
        let t = if retry_layer {
            TaskBuilder::new(serde_json::to_vec(&1_u64).unwrap()).max_attempts(3).build()
        } else {
            task(1)
        };
        let mut conn = pool.acquire().await.unwrap();
        apalis_sqlite::queries::push_tasks(&mut *conn, queue, &[t]).await.unwrap();
        drop(conn);
        let backend = storage::<u64>(&pool, queue, Duration::from_secs(5))
            .poll_with_strategy(Strategy::new().interval(Duration::from_millis(200)));
        let (errors, on_event) = error_counter();
        let ctx = Ctx::new(pool.clone(), Duration::ZERO);
        let before = capture.text().len();
        let run = stop_after(Duration::from_secs(if retry_layer { 10 } else { 20 }));
        if backoff {
            // 1 s, then 2 s (no jitter); tower's own exponential backoff through the retry layer.
            let waits = ExponentialBackoffMaker::new(Duration::from_secs(1), Duration::from_secs(60), 0.0, HasherRng::new())
                .unwrap()
                .make_backoff();
            WorkerBuilder::new("q4").backend(backend).data(ctx).on_event(on_event).retry(RetryPolicy::retries(2).with_backoff(waits)).build(failing_job).run_until(run).await.unwrap();
        } else if retry_layer {
            WorkerBuilder::new("q4").backend(backend).data(ctx).on_event(on_event).retry(RetryPolicy::retries(2)).build(failing_job).run_until(run).await.unwrap();
        } else {
            WorkerBuilder::new("q4").backend(backend).data(ctx).on_event(on_event).build(failing_job).run_until(run).await.unwrap();
        }
        let starts: Vec<i64> = sqlx::query_scalar("SELECT started_ms FROM trial_runs ORDER BY started_ms").fetch_all(&pool).await.unwrap();
        let gaps: Vec<i64> = starts.windows(2).map(|w| w[1] - w[0]).collect();
        let failed = sqlx::query("SELECT id, attempts, last_result FROM Jobs WHERE status IN ('Failed', 'Killed') AND attempts >= max_attempts")
            .fetch_all(&pool).await.unwrap().len();
        println!(
            "[Q4 retry_layer={retry_layer} backoff={backoff}] runs {}, gaps ms {gaps:?}, error events {}, final {:?}, listed by the failed-jobs query: {failed}",
            starts.len(),
            errors.load(Ordering::SeqCst),
            jobs_rows(&pool).await
        );
        println!("[Q4 retry_layer={retry_layer} backoff={backoff}] log lines:\n{}", &capture.text()[before..]);
    }
}

async fn panicking_job(n: u64, ctx: Data<Ctx>, attempt: Attempt) -> Result<(), BoxDynError> {
    record(&ctx.pool, n as i64, attempt.current(), now_ms(), None).await;
    assert!(n != 1, "synthetic panic");
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "trial #523"]
async fn q4b_panicking_job() {
    let capture = logs("info");
    for catch in [true, false] {
        let env = Env::open().await;
        let pool = env.pool();
        enqueue(&pool, "trial-q4b", 1).await;
        let before = capture.text().len();
        let later = pool.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(2)).await;
            enqueue(&later, "trial-q4b", 2).await;
        });
        let worker = {
            let pool = pool.clone();
            let backend = storage::<u64>(&pool, "trial-q4b", Duration::from_secs(5)).poll_with_strategy(Strategy::new().interval(Duration::from_millis(200)));
            let builder = WorkerBuilder::new("q4b").backend(backend).data(Ctx::new(pool, Duration::ZERO));
            if catch {
                tokio::spawn(builder.catch_panic().build(panicking_job).run_until(stop_after(Duration::from_secs(6))))
            } else {
                tokio::spawn(builder.build(panicking_job).run_until(stop_after(Duration::from_secs(6))))
            }
        };
        let result = worker.await;
        tokio::time::sleep(Duration::from_secs(3)).await;
        println!("[Q4b catch_panic={catch}] worker {result:?}; rows {:?}", jobs_rows(&pool).await);
        println!("[Q4b catch_panic={catch}] log lines:\n{}", &capture.text()[before..]);
    }
}

/// A worker whose fetch fails (the write lock is held past the 5 s busy timeout), under `Monitor` with [`take_over`].
#[tokio::test(flavor = "multi_thread")]
#[ignore = "trial #523"]
async fn q4c_worker_ended_by_a_database_error() {
    let capture = logs("info");
    for restart in [false, true] {
        let env = Env::open().await;
        let pool = env.pool();
        enqueue(&pool, "trial-q4c", 1).await;
        let starts = Arc::new(AtomicUsize::new(0));
        let (seen, wpool) = (Arc::clone(&starts), pool.clone());
        let before = capture.text().len();
        let monitor = Monitor::new()
            .shutdown_timeout(Duration::from_secs(1))
            .should_restart(move |_, _| restart)
            .register(move |restarts| {
                seen.fetch_add(1, Ordering::SeqCst);
                WorkerBuilder::new("q4c")
                    .backend(take_over(storage::<u64>(&wpool, "trial-q4c", Duration::from_secs(30)), "q4c", restarts).poll_with_strategy(Strategy::new().interval(Duration::from_millis(200))))
                    .data(Ctx::new(wpool.clone(), Duration::from_secs(60)))
                    .build(sleepy_job)
            });
        let (stop, rx) = tokio::sync::oneshot::channel::<()>();
        let running = tokio::spawn(monitor.run_with_signal(async move {
            rx.await.ok();
            Ok(())
        }));
        let runs = "SELECT count(*) FROM trial_runs";
        wait_for(&pool, runs, 1, Duration::from_secs(10)).await.expect("first run");
        let tx = WriteTx::begin_for_tests(&pool, ChangeFeed::new()).await.unwrap();
        tokio::time::sleep(Duration::from_secs(7)).await;
        tx.rollback().await.unwrap();
        let again = wait_for(&pool, runs, 2, Duration::from_secs(40)).await;
        println!(
            "[Q4c restart={restart}] write lock held 7 s; job interrupted by the worker's end ran again {again:?} after the lock was free; worker starts {}; rows {:?}",
            starts.load(Ordering::SeqCst),
            jobs_rows(&pool).await
        );
        stop.send(()).ok();
        println!("[Q4c restart={restart}] monitor: {:?}", running.await.unwrap());
        println!("[Q4c restart={restart}] log lines:\n{}", &capture.text()[before..]);
    }
}

// ---------------------------------------------------------------- Q5: upload cost

async fn small_write_job(n: u64, ctx: Data<Ctx>, attempt: Attempt) -> Result<(), BoxDynError> {
    record(&ctx.pool, n as i64, attempt.current(), now_ms(), None).await;
    Ok(())
}

/// An import chunk: 5 000 entries through the real write pipeline in one `WriteTx`.
async fn big_write_job(n: u64, app: Data<Router>) -> Result<(), BoxDynError> {
    let (status, took) = post(&app, &sgvs(5_000, now_ms() - 800 * 86_400_000 - n as i64 * 5_000 * 60_000)).await;
    println!("  5 000-entry job took {:.0} ms", ms(took));
    if status != StatusCode::OK {
        return Err(format!("big write {status}").into());
    }
    Ok(())
}

#[derive(Clone, Copy, Debug)]
enum Load {
    None,
    /// poll interval, jobs per second (0 = empty queue)
    Queue { poll_ms: u64, per_s: u64, second_file: bool },
    /// poll 1 s, empty small queue, and one 5 000-entry job every 5 s
    BigJob,
}

struct Running {
    stop: tokio::sync::oneshot::Sender<()>,
    handles: Vec<tokio::task::JoinHandle<()>>,
    errors: Arc<AtomicUsize>,
    _jobs_dir: Option<TempDir>,
}

async fn start_load(env: &Env, load: Load) -> Option<Running> {
    let (stop, rx) = tokio::sync::oneshot::channel::<()>();
    let signal = async move {
        rx.await.ok();
    }
    .shared();
    let (errors, on_event) = error_counter();
    let main = env.pool();
    let mut handles = Vec::new();
    let mut jobs_dir = None;
    match load {
        Load::None => return None,
        Load::Queue { poll_ms, per_s, second_file } => {
            let queue_pool = if second_file {
                let dir = TempDir::new().unwrap();
                let pool = db::sqlite_pool_options()
                    .connect_with(db::sqlite_connect_options(&dir.path().join("jobs.sqlite")))
                    .await
                    .unwrap();
                SqliteStorage::<()>::migrations().run(&pool).await.unwrap();
                jobs_dir = Some(dir);
                pool
            } else {
                main.clone()
            };
            let backend = storage::<u64>(&queue_pool, "trial-q5", Duration::from_secs(30))
                .poll_with_strategy(Strategy::new().interval(Duration::from_millis(poll_ms)));
            let worker = WorkerBuilder::new("q5")
                .backend(backend)
                .data(Ctx::new(main.clone(), Duration::ZERO))
                .on_event(on_event)
                .build(small_write_job)
                .run_until(signal.clone().map(Ok::<(), std::io::Error>));
            handles.push(tokio::spawn(async move { worker.await.unwrap() }));
            if per_s > 0 {
                let sig = signal.clone();
                handles.push(tokio::spawn(async move {
                    let mut every = tokio::time::interval(Duration::from_micros(1_000_000 / per_s));
                    let mut n = 0;
                    let enqueuing = async {
                        loop {
                            every.tick().await;
                            n += 1;
                            enqueue(&queue_pool, "trial-q5", n).await;
                        }
                    };
                    tokio::select! { _ = sig => {}, () = enqueuing => {} }
                }));
            }
        }
        Load::BigJob => {
            let backend = storage::<u64>(&main, "trial-q5-big", Duration::from_secs(30))
                .poll_with_strategy(Strategy::new().interval(Duration::from_secs(1)));
            let worker = WorkerBuilder::new("q5-big")
                .backend(backend)
                .data(env.app())
                .on_event(on_event)
                .build(big_write_job)
                .run_until(signal.clone().map(Ok::<(), std::io::Error>));
            handles.push(tokio::spawn(async move { worker.await.unwrap() }));
            let sig = signal.clone();
            let pool = main.clone();
            handles.push(tokio::spawn(async move {
                let mut every = tokio::time::interval(Duration::from_secs(5));
                let mut n = 0;
                let enqueuing = async {
                    loop {
                        every.tick().await;
                        n += 1;
                        enqueue(&pool, "trial-q5-big", n).await;
                    }
                };
                tokio::select! { _ = sig => {}, () = enqueuing => {} }
            }));
        }
    }
    Some(Running { stop, handles, errors, _jobs_dir: jobs_dir })
}

async fn stop_load(running: Option<Running>) -> usize {
    let Some(running) = running else { return 0 };
    running.stop.send(()).ok();
    for h in running.handles {
        h.await.unwrap();
    }
    running.errors.load(Ordering::SeqCst)
}

/// Returns (latencies, non-200 count, apalis error events, warn/error log lines).
async fn upload_run(load: Load, batch: usize, requests: usize, warmup: usize, gap: Duration) -> (Vec<Duration>, usize, usize, usize) {
    let capture = logs("info");
    let env = Env::open().await;
    let app = env.app();
    seed(&app).await;
    let running = start_load(&env, load).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let log_start = capture.text().len();
    let mut latencies = Vec::new();
    let mut failures = 0;
    let mut date = now_ms() - 30 * 86_400_000;
    for i in 0..warmup + requests {
        let body = if batch == 1 {
            date += 1_000;
            xdrip_round(date)
        } else {
            date += batch as i64 * 60_000;
            sgvs(batch, date)
        };
        let (status, took) = post(&app, &body).await;
        if i >= warmup {
            latencies.push(took);
            if status != StatusCode::OK {
                failures += 1;
            }
        }
        tokio::time::sleep(gap).await;
    }
    let errors = stop_load(running).await;
    let log_lines = capture.text()[log_start..]
        .lines()
        .filter(|l| l.contains(" WARN ") || l.contains(" ERROR "))
        .count();
    (latencies, failures, errors, log_lines)
}

/// Even, so each scenario order runs equally often.
const Q5_ROUNDS: usize = 6;

fn q5_scenarios() -> Vec<(&'static str, Load)> {
    vec![
        ("(a) no worker", Load::None),
        ("(b) empty queue, poll 1 s", Load::Queue { poll_ms: 1_000, per_s: 0, second_file: false }),
        ("(c) poll 1 s, 1 job/s", Load::Queue { poll_ms: 1_000, per_s: 1, second_file: false }),
        ("(d) poll 50 ms, 50 jobs/s", Load::Queue { poll_ms: 50, per_s: 50, second_file: false }),
        ("(e) = (d), jobs in a second file", Load::Queue { poll_ms: 50, per_s: 50, second_file: true }),
        ("(f) poll 1 s + 5 000-entry job every 5 s", Load::BigJob),
    ]
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "trial #523"]
async fn q5_upload_cost() {
    logs("info");
    println!("300 xDrip+ X2 rounds (one sgv) 50 ms apart after 20 warm-up, 105 000 entries seeded; ms");
    let scenarios = q5_scenarios();
    let mut cols: Vec<[Vec<f64>; 4]> = vec![Default::default(); scenarios.len()];
    // Interleaved: every round runs all scenarios, in alternating order, so drift on the machine hits all alike.
    for round in 1..=Q5_ROUNDS {
        let mut order: Vec<usize> = (0..scenarios.len()).collect();
        if round % 2 == 0 {
            order.reverse();
        }
        for i in order {
            let (label, load) = scenarios[i];
            let (lat, failures, errors, log_lines) = upload_run(load, 1, 300, 20, Duration::from_millis(50)).await;
            let (s, load_now) = (summary(&lat), loadavg());
            println!(
                "{label} round {round} (load {}): p50 {:.2} p95 {:.2} p99 {:.2} max {:.2}; over 50 ms {}; non-200 {failures}; apalis error events {errors}; warn/error lines {log_lines}",
                load_now, s[0], s[1], s[2], s[3],
                lat.iter().filter(|d| ms(**d) > 50.0).count()
            );
            for (c, v) in cols[i].iter_mut().zip(s) {
                c.push(v);
            }
        }
    }
    let alone = cols[0].clone();
    for ((label, _), cols) in scenarios.iter().zip(cols) {
        for (name, i) in [("p50", 0), ("p95", 1)] {
            let diff: Vec<f64> = cols[i].iter().zip(&alone[i]).map(|(x, a)| ((x - a) * 100.0).round() / 100.0).collect();
            println!("{label} {name} minus (a) in the same round: {diff:?}, median {:.2}", median(diff.clone()));
        }
        let [a, b, c, d] = cols;
        println!(
            "{label} MEDIAN of {Q5_ROUNDS}: p50 {:.2} p95 {:.2} p99 {:.2} max {:.2}",
            median(a), median(b), median(c), median(d)
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "trial #523"]
async fn q5g_large_uploads() {
    logs("info");
    println!("20 Juggluco-sized POSTs of 5 000 entries 1 s apart after 2 warm-up, 105 000 entries seeded; ms");
    let scenarios = q5_scenarios();
    for run in 1..=4 {
        let mut order = [&scenarios[0], &scenarios[2], &scenarios[3]];
        if run % 2 == 0 {
            order.reverse();
        }
        for (label, load) in order {
            let (lat, failures, errors, log_lines) = upload_run(*load, 5_000, 20, 2, Duration::from_secs(1)).await;
            let mut v: Vec<f64> = lat.iter().map(|d| ms(*d)).collect();
            v.sort_by(f64::total_cmp);
            println!(
                "{label} run {run}: min {:.1} median {:.1} max {:.1}; all {:?}; non-200 {failures}; apalis errors {errors}; warn/error lines {log_lines}",
                v[0], v[v.len() / 2], v[v.len() - 1],
                v.iter().map(|x| x.round() as i64).collect::<Vec<_>>()
            );
        }
    }
}

// ---------------------------------------------------------------- Q5b: pick-up latency

async fn pickup_job(_n: u64, ctx: Data<Ctx>, attempt: Attempt) -> Result<(), BoxDynError> {
    record(&ctx.pool, 0, attempt.current(), now_ms(), None).await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "trial #523"]
async fn q5b_pickup_latency() {
    logs("info");
    for (label, poll, samples) in [("poll 1 s", Some(Duration::from_secs(1)), 50), ("no poll strategy (default)", None, 10)] {
        let env = Env::open().await;
        let pool = env.pool();
        let (stop, rx) = tokio::sync::oneshot::channel::<()>();
        let signal = async move {
            rx.await.ok();
            Ok::<(), std::io::Error>(())
        };
        let ctx = Ctx::new(pool.clone(), Duration::ZERO);
        let handle = match poll {
            Some(p) => {
                let w = WorkerBuilder::new("q5b").backend(storage::<u64>(&pool, "trial-q5b", Duration::from_secs(30)).poll_with_strategy(Strategy::new().interval(p))).data(ctx).build(pickup_job).run_until(signal);
                tokio::spawn(async move { w.await.unwrap() })
            }
            None => {
                let w = WorkerBuilder::new("q5b").backend(storage::<u64>(&pool, "trial-q5b", Duration::from_secs(30))).data(ctx).build(pickup_job).run_until(signal);
                tokio::spawn(async move { w.await.unwrap() })
            }
        };
        tokio::time::sleep(Duration::from_secs(1)).await;
        let mut waits = Vec::new();
        for i in 0..samples {
            // Spread enqueue times over the poll interval.
            tokio::time::sleep(Duration::from_millis(137 * (i % 7))).await;
            let at = now_ms();
            enqueue(&pool, "trial-q5b", i).await;
            let limit = Duration::from_secs(70);
            wait_for(&pool, "SELECT count(*) FROM trial_runs", i as i64 + 1, limit).await.expect("picked up");
            let started: i64 = sqlx::query_scalar("SELECT max(started_ms) FROM trial_runs").fetch_one(&pool).await.unwrap();
            waits.push(Duration::from_millis((started - at) as u64));
        }
        stop.send(()).ok();
        handle.await.unwrap();
        let s = summary(&waits);
        println!("[Q5b {label}] {samples} samples: enqueue → start p50 {:.0} ms, max {:.0} ms", s[0], s[3]);
    }
}

// ---------------------------------------------------------------- Q6: same transaction

#[tokio::test(flavor = "multi_thread")]
#[ignore = "trial #523"]
async fn q6_enqueue_in_write_tx() {
    logs("info");
    let env = Env::open().await;
    let pool = env.pool();
    let jobs = "SELECT count(*) FROM Jobs";
    let mut tx = WriteTx::begin_for_tests(&pool, ChangeFeed::new()).await.unwrap();
    apalis_sqlite::queries::push_tasks(&mut *tx, "trial-q6", &[task(1)]).await.unwrap();
    tx.rollback().await.unwrap();
    let after_rollback = count(&pool, jobs).await;
    let mut tx = WriteTx::begin_for_tests(&pool, ChangeFeed::new()).await.unwrap();
    apalis_sqlite::queries::push_tasks(&mut *tx, "trial-q6", &[task(2)]).await.unwrap();
    tx.commit().await.unwrap();
    let after_commit = count(&pool, jobs).await;
    println!("[Q6] rows after rollback {after_rollback}, after commit {after_commit}");
    for run in 1..=3 {
        let started = Instant::now();
        for _ in 0..1_000 {
            let tx = WriteTx::begin_for_tests(&pool, ChangeFeed::new()).await.unwrap();
            tx.commit().await.unwrap();
        }
        let empty = started.elapsed();
        let started = Instant::now();
        for i in 0..1_000 {
            let mut tx = WriteTx::begin_for_tests(&pool, ChangeFeed::new()).await.unwrap();
            apalis_sqlite::queries::push_tasks(&mut *tx, "trial-q6", &[task(i)]).await.unwrap();
            tx.commit().await.unwrap();
        }
        let with_job = started.elapsed();
        println!(
            "[Q6] run {run}: empty WriteTx {:.1} µs, WriteTx + one enqueue {:.1} µs, enqueue adds {:.1} µs",
            empty.as_secs_f64() * 1e3,
            with_job.as_secs_f64() * 1e3,
            (with_job.as_secs_f64() - empty.as_secs_f64()) * 1e3
        );
    }
}

// ---------------------------------------------------------------- Q7: migrations

async fn schema(pool: &SqlitePool) -> Vec<String> {
    let mut out = Vec::new();
    for table in ["Jobs", "Workers"] {
        let cols = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT cid, name, type, \"notnull\", dflt_value, pk FROM pragma_table_info('{table}')"
        )))
        .fetch_all(pool)
        .await
        .unwrap();
        for c in cols {
            out.push(format!(
                "col {table} {} {} {} {} {:?} {}",
                c.get::<i64, _>(0),
                c.get::<String, _>(1),
                c.get::<String, _>(2),
                c.get::<i64, _>(3),
                c.get::<Option<String>, _>(4),
                c.get::<i64, _>(5)
            ));
        }
        let fks = sqlx::query(sqlx::AssertSqlSafe(format!("SELECT \"from\", \"table\", \"to\" FROM pragma_foreign_key_list('{table}')")))
            .fetch_all(pool)
            .await
            .unwrap();
        for f in fks {
            out.push(format!("fk {table} {} {} {}", f.get::<String, _>(0), f.get::<String, _>(1), f.get::<String, _>(2)));
        }
    }
    let idx = sqlx::query("SELECT name, tbl_name, coalesce(sql, '') FROM sqlite_master WHERE type = 'index' AND tbl_name IN ('Jobs', 'Workers')")
        .fetch_all(pool)
        .await
        .unwrap();
    for i in idx {
        let sql: String = i.get(2);
        let norm: String = sql
            .to_lowercase()
            .replace("if not exists ", "")
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        out.push(format!("index {} {} {norm}", i.get::<String, _>(1), i.get::<String, _>(0)));
    }
    out.sort();
    out
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "trial #523"]
async fn q7_migrations() {
    logs("info");
    // (i) two migrators on one database.
    let env = Env::open().await;
    let pool = env.pool();
    let theirs = SqliteStorage::<()>::migrations().run(&pool).await;
    println!("[Q7] apalis migrator after ours: {theirs:?}");
    let mut lenient = SqliteStorage::<()>::migrations();
    lenient.set_ignore_missing(true);
    let lenient_result = lenient.run(&pool).await;
    println!("[Q7] apalis migrator after ours with ignore_missing: {lenient_result:?}");
    let ours_again = sqlx::migrate!("../../migrations").run(&pool).await;
    println!("[Q7] our migrator after that: {ours_again:?}");

    // (ii) our consolidated migration vs the crate's 12 migrations.
    let ours = Env::open().await;
    let dir = TempDir::new().unwrap();
    let reference = db::sqlite_pool_options()
        .connect_with(db::sqlite_connect_options(&dir.path().join("apalis.sqlite")))
        .await
        .unwrap();
    SqliteStorage::<()>::migrations().run(&reference).await.unwrap();
    let a = schema(&ours.pool()).await;
    let b = schema(&reference).await;
    let only_ours: Vec<_> = a.iter().filter(|x| !b.contains(x)).collect();
    let only_theirs: Vec<_> = b.iter().filter(|x| !a.contains(x)).collect();
    println!("[Q7] parity: {} items, only in ours {only_ours:#?}, only in the crate's {only_theirs:#?}", a.len());
    assert!(only_ours.is_empty() && only_theirs.is_empty(), "schema parity");
    // The consolidated schema works with the crate: enqueue, run, ack.
    enqueue(&ours.pool(), "trial-q7", 1).await;
    let w = WorkerBuilder::new("q7")
        .backend(storage::<u64>(&ours.pool(), "trial-q7", Duration::from_secs(5)).poll_with_strategy(Strategy::new().interval(Duration::from_millis(100))))
        .data(Ctx::new(ours.pool(), Duration::ZERO))
        .build(small_write_job)
        .run_until(stop_after(Duration::from_secs(2)));
    w.await.unwrap();
    println!("[Q7] job on the consolidated schema: {:?}", jobs_rows(&ours.pool()).await);
}

// ---------------------------------------------------------------- Q8: shutdown

struct Q8 {
    label: &'static str,
    job: Duration,
    /// signal this long after the job started
    signal_after: Duration,
    deadline: bool,
}

async fn q8_run(case: Q8) {
    let env = Env::open().await;
    let pool = env.pool();
    enqueue(&pool, "trial-q8", 1).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let signal = async move {
        rx.await.ok();
    }
    .shared();
    let server = tokio::spawn(serve_with(listener, env.app(), signal.clone(), HEADER_READ_TIMEOUT, SHUTDOWN_GRACE));
    let limit = if case.deadline { SHUTDOWN_GRACE } else { Duration::from_secs(40) };
    let wpool = pool.clone();
    let monitor = Monitor::new().shutdown_timeout(limit).should_restart(|_, _| true).register(move |restarts| {
        WorkerBuilder::new("t1scout")
            .backend(take_over(storage::<u64>(&wpool, "trial-q8", Duration::from_secs(30)), "t1scout", restarts).poll_with_strategy(Strategy::new().interval(Duration::from_millis(200))))
            .data(Ctx::new(wpool.clone(), case.job))
            .build(sleepy_job)
    });
    let worker = tokio::spawn(monitor.run_with_signal(signal.clone().map(Ok::<(), std::io::Error>)));
    wait_for(&pool, "SELECT count(*) FROM trial_runs", 1, Duration::from_secs(10)).await.expect("job started");
    tokio::time::sleep(case.signal_after).await;
    let signalled = Instant::now();
    tx.send(()).ok();
    let worker_result = format!("{:?} after {:.2} s", worker.await.unwrap(), signalled.elapsed().as_secs_f64());
    let server_result = server.await.unwrap();
    env.store.close().await;
    let total = signalled.elapsed();
    let path = env.path();
    let reopened = Store::open(&path).await.unwrap();
    let after = jobs_rows(reopened.pool()).await;
    // Restart right away: does the job run again?
    let rpool = reopened.pool().clone();
    let runs_before = count(&rpool, "SELECT count(*) FROM trial_runs").await;
    WorkerBuilder::new("t1scout")
        .backend(take_over(storage::<u64>(&rpool, "trial-q8", Duration::from_secs(30)), "t1scout", 0).poll_with_strategy(Strategy::new().interval(Duration::from_millis(200))))
        .data(Ctx::new(rpool.clone(), Duration::ZERO))
        .build(sleepy_job)
        .run_until(stop_after(Duration::from_secs(5)))
        .await
        .unwrap();
    let runs_after = count(&rpool, "SELECT count(*) FROM trial_runs").await;
    println!(
        "[Q8 {}] signal → Store::close {:.2} s (limit {} s); worker: {worker_result}; server: {server_result:?}; Jobs after shutdown: {after:?}; reran after restart: {}",
        case.label,
        total.as_secs_f64(),
        SHUTDOWN_GRACE.as_secs(),
        runs_after > runs_before
    );
    drop(env);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "trial #523"]
async fn q8_shutdown() {
    logs("info");
    for case in [
        Q8 { label: "2 s job running at the signal, with deadline", job: Duration::from_secs(2), signal_after: Duration::from_millis(500), deadline: true },
        Q8 { label: "30 s job running at the signal, with deadline", job: Duration::from_secs(30), signal_after: Duration::from_millis(500), deadline: true },
        Q8 { label: "job finished 100 ms before the signal, with deadline", job: Duration::ZERO, signal_after: Duration::from_millis(100), deadline: true },
        Q8 { label: "12 s job, signal 9 s after it started (worker older than the grace period), with deadline", job: Duration::from_secs(12), signal_after: Duration::from_secs(9), deadline: true },
        Q8 { label: "30 s job running at the signal, no deadline", job: Duration::from_secs(30), signal_after: Duration::from_millis(500), deadline: false },
    ] {
        q8_run(case).await;
    }
}

// ---------------------------------------------------------------- Q9: clock changes

#[test]
#[ignore = "trial #523"]
fn q9_dst() {
    use jiff_cron::jiff::civil::date;
    let at = |y: i16, m: i8, d: i8, h: i8, mi: i8, tz: &str| date(y, m, d).at(h, mi, 0, 0).in_tz(tz).unwrap();
    for (expr, from, n) in [
        ("0 30 2 * * *", at(2027, 3, 26, 12, 0, "Europe/Warsaw"), 3),
        ("0 30 2 * * *", at(2027, 10, 30, 12, 0, "Europe/Warsaw"), 3),
        ("0 0 * * * *", at(2027, 3, 28, 0, 30, "Europe/Warsaw"), 4),
        ("0 0 * * * *", at(2027, 10, 31, 0, 30, "Europe/Warsaw"), 5),
        ("0 30 2 * * *", at(2027, 3, 27, 12, 0, "UTC"), 3),
    ] {
        let s = jiff_cron::Schedule::from_str(expr).unwrap();
        let ticks: Vec<String> = s.after(from.clone()).take(n).map(|t| format!("{t} = {}", t.timestamp())).collect();
        println!("[Q9] {expr} after {from}: {ticks:#?}");
    }
}

/// A schedule whose only tick is already 10 s in the past (a stepped clock or an overrun).
struct PastTick(bool);

impl apalis_cron::Schedule<TimeZone> for PastTick {
    fn next_tick(&mut self, _: &TimeZone) -> Option<Tick> {
        if self.0 {
            return None;
        }
        self.0 = true;
        Some(Tick::new((now_s() - 10) as u64))
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "trial #523"]
async fn q9_past_tick() {
    logs("info");
    let env = Env::open().await;
    let (errors, on_event) = error_counter();
    let result = WorkerBuilder::new("q9")
        .backend(CronScheduler::new(PastTick(false)).with_timezone(TimeZone::UTC))
        .data(Ctx::new(env.pool(), Duration::ZERO))
        .on_event(on_event)
        .build(tick_job)
        .run_until(stop_after(Duration::from_secs(3)))
        .await;
    println!(
        "[Q9 past tick] worker result {result:?}; error events {}; runs {}",
        errors.load(Ordering::SeqCst),
        count(&env.pool(), "SELECT count(*) FROM trial_runs").await
    );
}

// ---------------------------------------------------------------- Q11: idle cost and growth

#[tokio::test(flavor = "multi_thread")]
#[ignore = "trial #523"]
async fn q11_idle_cost() {
    // sqlx logs every statement at debug under `sqlx::query`; counted below.
    let capture = logs("info,sqlx::query=debug");
    let minutes = std::env::var("T1SCOUT_TRIAL_IDLE_MIN").ok().and_then(|v| v.parse().ok()).unwrap_or(10_u64);
    let only: usize = std::env::var("T1SCOUT_TRIAL_IDLE").unwrap().parse().unwrap();
    for (label, poll, heartbeat) in [
        ("poll 1 s, heartbeat 30 s", Some(Duration::from_secs(1)), 30),
        ("poll 1 s, heartbeat 5 s", Some(Duration::from_secs(1)), 5),
        ("no poll strategy (default), heartbeat 30 s", None, 30),
    ]
    .into_iter()
    .skip(only)
    .take(1)
    {
        let heartbeat = Duration::from_secs(heartbeat);
        let env = Env::open().await;
        let pool = env.pool();
        let wal = env.path().with_extension("sqlite-wal");
        let _: (i64, i64, i64) = sqlx::query_as("PRAGMA wal_checkpoint(TRUNCATE)").fetch_one(&pool).await.unwrap();
        let db_before = std::fs::metadata(env.path()).unwrap().len();
        let log_start = capture.text().len();
        let ctx = Ctx::new(pool.clone(), Duration::ZERO);
        let run = stop_after(Duration::from_secs(minutes * 60));
        match poll {
            Some(p) => WorkerBuilder::new("q11").backend(storage::<u64>(&pool, "trial-q11", heartbeat).poll_with_strategy(Strategy::new().interval(p))).data(ctx).build(small_write_job).run_until(run).await.unwrap(),
            None => WorkerBuilder::new("q11").backend(storage::<u64>(&pool, "trial-q11", heartbeat)).data(ctx).build(small_write_job).run_until(run).await.unwrap(),
        }
        let text = capture.text()[log_start..].to_owned();
        let statements = text.lines().filter(|l| l.contains("sqlx::query")).count();
        let fetches = text.lines().filter(|l| l.contains("sqlx::query") && l.contains("RETURNING")).count();
        let heartbeats = text.lines().filter(|l| l.contains("sqlx::query") && l.contains("UPDATE Workers SET")).count();
        let (_, frames, _): (i64, i64, i64) = sqlx::query_as("PRAGMA wal_checkpoint(PASSIVE)").fetch_one(&pool).await.unwrap();
        let wal_bytes = std::fs::metadata(&wal).map(|m| m.len()).unwrap_or(0);
        let db_after = std::fs::metadata(env.path()).unwrap().len();
        println!(
            "[Q11 {label}] {minutes} min: statements {statements} ({:.1}/min; fetch UPDATEs {fetches}, heartbeat statements {heartbeats}); WAL frames {frames}, -wal file {wal_bytes} B; DB {db_before} → {db_after} B",
            statements as f64 / minutes as f64
        );
        if let Some(sample) = text.lines().find(|l| l.contains("sqlx::query") && l.contains("UPDATE")) {
            println!("[Q11] sample statement line: {}", &sample[..sample.len().min(300)]);
        }
    }

}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "trial #523"]
async fn q11_fetch_with_many_finished_rows() {
    logs("info");
    let env = Env::open().await;
    let pool = env.pool();
    sqlx::raw_sql(
        "INSERT INTO Workers (id, worker_type, storage_name, layers, last_seen) VALUES ('old', 'trial-q11', 'SqliteStorage', '', 0);
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 500000)
         INSERT INTO Jobs (job, id, job_type, status, attempts, max_attempts, run_at, last_result, lock_at, lock_by, done_at, priority, metadata, idempotency_key)
         SELECT x'31', printf('%026d', i), 'trial-q11', 'Done', 1, 25, 1700000000 + i, 'null', 1700000000 + i, 'old', 1700000000 + i, 0, '{}', NULL FROM n",
    )
    .execute(&pool)
    .await
    .unwrap();
    let db_size = std::fs::metadata(env.path()).unwrap().len();
    let plan: Vec<String> = sqlx::query(sqlx::AssertSqlSafe(format!("EXPLAIN QUERY PLAN {FETCH_NEXT_SQL}")))
        .bind("q11")
        .bind("trial-q11")
        .bind(10)
        .bind(now_s())
        .fetch_all(&pool)
        .await
        .unwrap()
        .iter()
        .map(|r| r.get::<String, _>(3))
        .collect();
    println!("[Q11] EXPLAIN QUERY PLAN of fetch_next with 500 000 Done rows (DB {db_size} B): {plan:#?}");
    sqlx::query("INSERT INTO Workers (id, worker_type, storage_name, layers, last_seen) VALUES ('q11', 'trial-q11', 'SqliteStorage', '', 0)").execute(&pool).await.unwrap();
    let config = Config::default().queue("trial-q11");
    let ctx = WorkerContext::new("q11");
    let mut times = Vec::new();
    for _ in 0..20 {
        let started = Instant::now();
        let mut tx = pool.begin().await.unwrap();
        let got = apalis_sqlite::queries::fetch_next(&mut *tx, &config, &ctx).await.unwrap();
        tx.commit().await.unwrap();
        assert!(got.is_empty());
        times.push(started.elapsed());
    }
    let s = summary(&times);
    println!("[Q11] empty fetch with 500 000 Done rows: p50 {:.3} ms, max {:.3} ms (20 fetches)", s[0], s[3]);
}

/// `queries/backend/fetch_next.sql` of apalis-sqlite 1.5.0, copied for `EXPLAIN QUERY PLAN`.
const FETCH_NEXT_SQL: &str = "UPDATE Jobs SET status = 'Queued', lock_by = ?1, lock_at = strftime('%s', 'now')
WHERE ROWID IN (
    WITH candidates AS (
        SELECT * FROM (SELECT ROWID, priority, run_at, id FROM Jobs WHERE job_type = ?2 AND status = 'Pending'
            AND lock_by IS NULL AND (run_at IS NULL OR run_at <= ?4) ORDER BY priority DESC, run_at ASC, id ASC LIMIT ?3)
        UNION ALL
        SELECT * FROM (SELECT ROWID, priority, run_at, id FROM Jobs WHERE job_type = ?2 AND status = 'Failed'
            AND attempts < max_attempts AND (run_at IS NULL OR run_at <= ?4) ORDER BY priority DESC, run_at ASC, id ASC LIMIT ?3)
    )
    SELECT ROWID FROM candidates ORDER BY priority DESC, run_at ASC, id ASC LIMIT ?3
) RETURNING *";
