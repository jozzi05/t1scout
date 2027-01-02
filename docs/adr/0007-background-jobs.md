# ADR 0007: Background and repeating jobs

- Status: proposed
- Date: 2027-01-02

## Context

Several planned features need work that runs outside a request: the Nightscout sync and import (#203), push
notifications, webhooks, alarm checks, retention clean-up and the failed-authentication audit flush that
[ADR 0003](0003-auth-and-audit.md) keeps off the request path. Some of that work must survive a restart, some must
retry after a failure, some repeats on a schedule. The server has nothing for this yet, and without a decision each
feature would build its own loop.

t1scout stays one program with one SQLite file ([ADR 0001](0001-stack.md)): no Redis, no PostgreSQL, no second
service. Storage rules come from [ADR 0006](0006-storage-schema.md): one migration set, STRICT tables, every write in
a `WriteTx` with an audit entry. Shutdown has 8 seconds (`SHUTDOWN_GRACE` in `crates/t1scout/src/serve.rs`), below
Docker's 10 second stop timeout.

The maintainer asked for a trial of `apalis` with `apalis-sqlite` (jobs saved in our SQLite file) and `apalis-cron`
(schedules) before deciding (#523). This ADR records the decision, the measurements behind it and the rules for
writing a job.

## The trial

The trial lives on the branch
[`spike/523-background-jobs-trial`](https://github.com/jozzi05/t1scout/tree/spike/523-background-jobs-trial). It is
never merged. It adds the crates, a migration with the apalis tables, and `crates/t1scout/src/jobs_trial.rs`: one
ignored test per question, wired to the real `Store::open` (production pool options and pragmas, our migrations), the
real router for uploads and the real `serve_with` for shutdown. `TRIAL-523.md` on that branch holds the raw output.

Versions: `apalis` 1.5.0, `apalis-sqlite` 1.5.0, `apalis-cron` 1.6.0 (with its `jiff` feature and `jiff-cron` 0.3.0),
`apalis-core` 1.5.0, sqlx 0.9.1, SQLite in WAL mode with `synchronous = NORMAL`.

Machine: AMD Ryzen 5 5600X (6 cores, 12 threads), 23 GB RAM, Linux 6.18 under WSL2, ext4 on an SSD; release build,
multi-thread tokio runtime. Timings are from one test per process, run one after another with nothing else building.
A single user's self-hosted server is usually slower (a small VPS or a Raspberry Pi), so read the numbers as relative:
with jobs against without jobs on the same machine.

To rerun one question:

```bash
cargo test --release -q -p t1scout --lib jobs_trial::<test> -- --ignored --exact --test-threads=1 --nocapture
```

The tests are `q1_killed_during_job`, `q1b_killed_after_finish_before_ack`, `q2_off_at_scheduled_time`,
`q3_longer_than_interval`, `q4_retries_used_up`, `q5_upload_cost`, `q5g_large_uploads`, `q5b_pickup_latency`,
`q6_enqueue_in_write_tx`, `q7_migrations`, `q8_shutdown`, `q9_dst`, `q9_past_tick` and `q11_idle_cost`. Binary size:
`cargo build --release -p t1scout` with and without `--features jobs-trial`.

## Results

### 1. The server is killed during a job

Measured by running a worker in a child process, killing it with SIGKILL while a job runs, and starting a new one
like `docker restart` does (one run per case).

| Worker setup | Job runs again after the restart |
|---|---|
| Fixed worker name, default 30 s heartbeat, restart after 1 s | after 29.6 s; until then every start fails with `WORKER_ALREADY_EXISTS` |
| Fixed worker name, 30 s heartbeat, restart after 35 s | 0.1 s after the start |
| Fixed worker name, 5 s heartbeat, restart after 1 s | after 5.3 s; the starts in between fail with `WORKER_ALREADY_EXISTS` |
| New worker name per start, 30 s heartbeat | after 60.0 s (orphan timeout: 2 missed heartbeats); the old name stays in `Workers` |

Yes, the job runs again. A killed job stays `Running` in the table. When a worker starts under the same name, it takes
back its own orphaned jobs at once, but the crate refuses to register a name whose last heartbeat is newer than one
heartbeat interval. A worker with a new name only picks up orphans after two missed heartbeats, and every start
leaves a row behind. The rerun shows `attempts = 1` and `last_result = "Re-enqueued due to worker heartbeat
timeout."`.

Killed 50 ms after a job finished (Q1b): the job was already `Done` with `attempts = 1` and did not run again. The
crate writes the result in a batch shortly after the handler returns, so a kill inside that short window can still
run a finished job a second time. Jobs must be idempotent.

### 2. The server was off at the scheduled time

A schedule firing every 2 s ran, the worker stopped for 7 s, then started again (one run for each form below).
The ticks inside the gap were **skipped, not made up**, both when the schedule runs its handler directly and when it
is piped into the SQLite queue. The first tick after the restart came at the next schedule point (1–2 s later).
Nothing in `apalis-cron` is stored: it computes the next tick from the wall clock and remembers nothing.

### 3. A run takes longer than its interval

Tick every 1 s, job takes 2.5 s, 12 s window, one run per case:

| Form | Runs | Most at once | Outcome |
|---|---|---|---|
| Direct, default concurrency | 12 | 3 | runs overlap |
| Direct, `.concurrency(1)` | 1 | 1 | the worker **stops with an error** (`OutOfRange`: the next tick was already in the past) |
| Piped into the queue, default concurrency | 12 | 3 | runs overlap |
| Piped into the queue, `.concurrency(1)` | 5 | 1 | no overlap; ticks that fall during a run are skipped, nothing piles up |

Runs overlap by default. The worker runs tasks with unbounded concurrency unless `.concurrency(n)` is set. Only the
piped form with a concurrency of 1 is safe. In the direct form the cron stream works out its next delay only when the
worker polls it again, which is after a busy run, so the delay is negative. After that error the stream keeps
returning it (it keeps the stale tick), so the worker is gone for good. The piped form polls the cron stream again as
soon as a tick is queued, so the delay always exists before the job starts. A schedule that itself returns a past
tick (`q9_past_tick`) stops the worker the same way, with 0 error events and 0 runs: nothing reports it, the
schedule just stops.

### 4. A job uses up its retries

One job that always fails, one run per case:

- `max_attempts(3)` plus a retry layer of 2: 3 runs back to back (1 ms and 0 ms apart), then `status = Failed`,
  `attempts = 3/3`, `last_result = {"Err":"synthetic failure"}`.
- Without a retry layer, default `max_attempts` 25: 25 runs, 2–208 ms apart, then `Failed`, `attempts = 25/25`.

There is **no backoff**. The retry layer retries in memory at once, and the queue takes a failed row back on the next
poll. The row stays in `Jobs` with status `Failed` and the last error. The query `status IN ('Failed','Killed') AND
attempts >= max_attempts` lists it.

The owner sees **nothing** by default. The crate wrote no warning or error log line: the only lines were "Worker …
started/stopped" at INFO. A failure only shows up as a worker event (`on_event`), and we have to log it ourselves.

### 5. Upload cost

Setup: production pool options, 105 000 generated entries already stored, 20 warm-up requests. Then 300 xDrip+ style
uploads (one `sgv` in an array, `POST /api/v1/entries`), 50 ms apart, through the real router. Three runs per
scenario; the table shows the median of each statistic over the three runs, in milliseconds. All 5 400 uploads
returned 200.

| Scenario | p50 | p95 | p99 | max |
|---|---|---|---|---|
| (a) no worker | 2.11 | 8.17 | 16.10 | 27.37 |
| (b) worker, empty queue, poll every 1 s | 2.84 | 9.78 | 13.71 | 20.48 |
| (c) poll every 1 s, 1 small write job per second | 2.22 | 8.27 | 12.91 | 52.97 |
| (d) poll every 50 ms, 50 small write jobs per second | 2.72 | 7.33 | 13.20 | 19.08 |
| (e) as (d), jobs in a second SQLite file | 2.98 | 6.11 | 8.69 | 14.26 |
| (f) poll every 1 s, a 5 000-entry write job every 5 s | 2.23 | 8.40 | 15.32 | 189.63 |

The run-to-run spread inside one scenario (p50 2.07–2.95 ms in (f), 2.73–4.43 ms in (b)) is as large as the
differences between scenarios. **Polling and small jobs cost no measurable upload time.** A job that writes 5 000
entries in one transaction holds the write lock. An upload that arrives then waits for it: the max went up to about
190 ms, while p95 and p99 did not change.

Large uploads (Juggluco-sized, 5 000 entries per POST, 20 per run, 1 s apart, 3 runs): median per run 255, 147 and
174 ms with no worker; 188, 114 and 120 ms at 1 job per second; 176, 144 and 146 ms at 50 jobs per second. Same
conclusion: the noise is larger than any cost.

Pick-up delay (Q5b): with a poll interval of 1 s, a new job started 566 ms after the enqueue at p50 (max 992 ms, 50
samples). Without a poll strategy the crate only looks when the heartbeat fires: p50 29.6 s (10 samples).

### 6. Main database or a second file

The main one. Enqueueing inside our `WriteTx` is atomic: after a rollback 0 job rows, after a commit 1. Measured over
1 000 commits per run, 3 runs in each of 2 sessions: an empty `WriteTx` takes 112–386 µs per commit, and one enqueue
adds 65–756 µs (median 273 µs). The spread comes from WAL checkpoints landing inside a run. A second file gives
up that atomicity, and the upload numbers show nothing to win: (e) is within the noise of (d).

### 7. Fit with our migrations

The crate ships its own migrator (12 migrations, versions from 2022, plain `CREATE TABLE`, not STRICT). It can't
share our `_sqlx_migrations` table:

- The crate's migrator run after ours fails with `VersionMissing(1)`.
- With `ignore_missing` it fails on `duplicate column name: priority`, because our migration already made the tables.
- Our migrator run after the crate's fails with `VersionMissing(20220530084123)`.

What works: one migration of ours (`<timestamp>_jobs.sql`) that creates the end state of the crate's 12 migrations,
the `Jobs` and `Workers` tables and their 14 indexes. A parity test builds both schemas in memory and compares tables,
columns, types, defaults, primary keys, foreign keys and indexes: 37 items, no difference. A job runs on our schema
(`Done`, `attempts = 1`).

Never call `SqliteStorage::setup`. Besides running the crate's migrator, it sets `PRAGMA synchronous = OFF` on the
connection. apalis-sqlite 1.5.0 does not build without its `migrate` feature even though we don't use the migrator.

### 8. Shutdown within 8 seconds

Setup: one shutdown signal for the server and the worker, then `Store::close`, a restart, and a check whether the job
runs again (one run per case).

| Case | Signal to `Store::close` | Job after the restart |
|---|---|---|
| 2 s job running, worker under an 8 s deadline | 1.48 s | `Done`, not run again |
| Job finished 100 ms before the signal | 0.00 s | `Done`, not run again |
| 30 s job running, worker under an 8 s deadline | 7.48 s; deadline hit, worker dropped | left `Running`; ran again after the restart |
| 30 s job running, no deadline | 29.49 s | `Done` |

The worker stops taking new jobs and waits for running ones, **with no deadline of its own**. It stays within 8
seconds only if we wrap it in `tokio::time::timeout(SHUTDOWN_GRACE, …)` next to the HTTP drain. A job cut off by the
deadline runs again after the restart, as in Q1.

### 9. Clock changes

`jiff-cron`, Europe/Warsaw, 2027 (computed next ticks):

| Schedule | Spring forward, 28 March | Fall back, 31 October |
|---|---|---|
| daily 02:30 | runs at 03:30 CEST (02:30 does not exist) | runs once, at 02:30 CET |
| hourly | 01:00, 03:00, 04:00 (no 02:00) | 02:00 CEST and 02:00 CET (both real hours) |
| daily 02:30 in UTC | unaffected | unaffected |

That is correct behaviour. The `cron` crate behind apalis-cron's default `cron` feature, measured the same way,
skipped the 02:30 run on 28 March entirely and ran it twice on 31 October. Its default feature also pulls in
`chrono-tz` and `chrono`, which have unmaintained advisories (RUSTSEC-2026-0543 and RUSTSEC-2026-0555). Use the `jiff`
feature.

### 10. Binary size, crates, licences

Release binary without the embedded UI:

Q10_PLACEHOLDER

### 11. Idle cost

Q11_PLACEHOLDER

## Decision

Use **`apalis` with `apalis-sqlite`** for saved jobs, in the main database, and **`apalis-cron` piped into the
SQLite queue** for schedules, under the rules below. The trial answered every question. The gaps it found (no
backoff, no failure log, no shutdown deadline, a crashed worker on a past tick, the register refusal after a quick
restart) are small and handled by the rules, not by a fork or our own queue.

### Which work uses what

| Work | How it runs | Why |
|---|---|---|
| Nightscout sync and import (#203) | saved jobs, one bounded chunk per job (a page of one collection), with the progress cursor in a table of ours | long-running, must survive a restart and resume; reruns are harmless because entries are deduplicated by identifier |
| Push notifications | saved job per notification, enqueued in the same `WriteTx` as the change that causes it | must survive a restart and retry; delivery is at least once |
| Webhooks | saved job per delivery, enqueued in the same `WriteTx` | as push notifications |
| Alarm checks | plain in-process task, run after each new reading and on a `tokio::time::interval` | it looks at current data, so a missed run is harmless and the next one decides; raising an alarm enqueues a push job |
| Retention and clean-up (ours and the `Jobs` table) | a daily schedule in UTC, piped into the queue, concurrency 1 | a missed day is caught up by the next (it deletes everything older than the cutoff); failures show up next to other jobs |
| Failed-authentication audit flush | plain in-process task: counters in memory, flushed on an interval and once during shutdown | the point is not to write on the request path; a saved job would write per failure. Losing the last interval on a kill is accepted |

The test for a saved job: the work must happen even if the server stops right after the request that caused it. If
the next run repeats the check from current data, it stays an in-process task.

### Rules for writing a job

1. **Idempotent.** A job can run more than once (kill during the job, kill before the result is written, a run cut
   off by the shutdown deadline). Writes use natural keys or upserts. External calls (push, webhooks) carry a
   delivery id the receiver can use to drop duplicates.
2. **Payload is ids, never health data.** `Jobs.job` and `Jobs.last_result` end up in backups and stay until retention
   removes them. A job loads what it needs when it runs. Errors written as results must not contain readings or
   tokens either.
3. **Writes go through the core services** in a `WriteTx` with a `system` actor, so every write a job makes has an
   audit entry ([ADR 0003](0003-auth-and-audit.md)).
4. **Enqueue inside the `WriteTx`** of the change that causes the job, with `apalis_sqlite::queries::push_tasks` on the
   transaction. At most one job, or one small batch, per request: it is one `INSERT` per task, about 0.3 ms each.
5. **Retries with backoff are ours.** Set `max_attempts` per job type (a small number, not the default 25). A job
   that must wait between attempts returns an error only after its own delay, or re-enqueues itself with a later
   `run_at`. Never rely on the crate's retries for spacing; it has none.
6. **Failures are logged.** Every worker has an `on_event` handler that logs failed runs at WARN with the job type and
   id, and at ERROR when the attempts are used up. When a status page or field exists, it reads the
   `Failed`/`Killed` rows with `attempts >= max_attempts`.
7. **Long work is split.** A job holds the single write lock for as long as its transaction lasts (about 190 ms for
   5 000 entries). Write in chunks of at most a few thousand rows per transaction.
8. **Shutdown.** Workers get the same shutdown signal as the HTTP server and run under
   `tokio::time::timeout(SHUTDOWN_GRACE, …)`, in parallel with the HTTP drain. A job longer than a few seconds
   checks for the shutdown and stops at a chunk boundary; anything cut off runs again after the restart (rule 1).
9. **Worker names and heartbeat.** One fixed worker name per queue (the name is the same after every restart, so the
   worker takes back its own orphaned jobs at once), heartbeat 5 s. A worker start that fails with
   `WORKER_ALREADY_EXISTS` is retried every second; after a quick restart that takes at most one heartbeat.
10. **Workers are supervised.** A worker that returns an error (a failed start, a cron stream error) is logged at ERROR
    and started again after a short delay. A stopped schedule is otherwise silent.
11. **Poll interval 1 s** (`poll_with_strategy(Strategy::new().interval(…))`). Without it, jobs wait for the
    30 s heartbeat.
12. **Concurrency is set explicitly** on every worker (`.concurrency(n)`); the default is unbounded. Schedules use
    concurrency 1.
13. **Schedules** are `apalis-cron` with the `jiff` feature, piped into a SQLite queue (`pipe_to`), never run
    directly. Times are UTC, unless something the user sees needs local time, and then in the user's time zone via
    `jiff`. A missed tick is skipped, so a schedule does work "since the last successful run", never "the work of
    this tick".
14. **Tables and migrations.** The `Jobs` and `Workers` tables live in the main database and are created by our own
    migration, a copy of the crate's end state. They are an exception to ADR 0006's STRICT and CHECK rules, because
    the crate's queries expect its own types. Every apalis upgrade that adds a crate migration needs a matching
    migration of ours, and the parity test must pass. Never call `SqliteStorage::setup` or the crate's migrator.
15. **Retention** of `Jobs` is our chunked `DELETE` of `Done` rows older than a set age, and of `Failed` rows older
    than a longer one, in the daily clean-up. Never the crate's `vacuum`: it runs a full-database `VACUUM`.
16. **Dependency features.** `apalis` with `default-features = false`; `apalis-sqlite` with `default-features =
    false` and only `json` and `migrate` (no `tokio-comp`: that feature turns on sqlx's rustls TLS for no use on
    SQLite); `apalis-cron` with `default-features = false` and `jiff`. apalis-sqlite also turns on sqlx's `sqlite`
    umbrella in our build (`load-extension`, `deserialize`, `unlock-notify`); we never call those APIs.

## Alternatives considered

| Option | Saved jobs and restarts | Schedules | Cost | Why not |
|---|---|---|---|---|
| **apalis + apalis-sqlite + apalis-cron** (chosen) | yes, in our file, in our transaction | yes, with correct DST through `jiff` | 27 crates, about 1 MB | — |
| Plain `tokio` tasks with a small table of our own | yes, if we write the fetch, lock, retry, orphan recovery and heartbeat ourselves | `tokio::time::interval` plus our own next-time code and DST handling | no new crates | all of the queue is custom code, which AGENTS.md rules out when a maintained crate does it; the gaps apalis leaves are a few lines each |
| `tokio-cron-scheduler` | no saved jobs in SQLite (its stores are in memory or external services) | yes | a second cron and time-zone stack | covers only schedules; we'd still need a queue |
| Queues that only support PostgreSQL (`sqlxmq`, `underway`) | — | — | — | need PostgreSQL, out of scope |
| A second SQLite file for jobs | yes | yes | one more file to back up | loses the atomic enqueue with the data; no upload time to win (Q5 e) |

## Consequences

- New features that need background work use the table above and the rules, not their own loop.
- The first feature that needs a job adds the crates, the `Jobs`/`Workers` migration with the parity test, the
  worker start, supervision, the `on_event` logging and the shutdown wiring, in its own small PR before the feature.
- Backups contain the job tables. Rule 2 keeps health data out of them.
- Each apalis upgrade is checked against the crate's migrations (rule 14) and its default features (rule 16).
