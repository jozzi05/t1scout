# ADR 0007: Background and repeating jobs

- Status: accepted
- Date: 2027-01-02

## Context

Several planned features need work that runs outside a request: syncing from the old Nightscout site, push
notifications, webhooks, alarm checks and clean-up. Some of it must survive a restart, some must be retried after a
failure, some repeats on a schedule. Without a decision, each feature would build its own loop.

t1scout stays one program with one SQLite file ([ADR 0001](0001-stack.md)), so a separate queue service is out.
Every write goes through a `WriteTx` with an audit entry ([ADR 0006](0006-storage-schema.md),
[ADR 0003](0003-auth-and-audit.md)). Shutdown has 8 seconds (`SHUTDOWN_GRACE` in `crates/t1scout/src/serve.rs`),
because Docker kills the container after 10.

We tried `apalis` with `apalis-sqlite` (jobs saved in our database) and `apalis-cron` (schedules) before deciding
(#523).

## Decision

Use **`apalis` with `apalis-sqlite`** for saved jobs, in the main database. Use **`apalis-cron`, piped into the
saved queue,** for schedules. Work that only looks at current data stays a plain `tokio` task.

The trial answered every question and nothing in it rules the crates out. They do have gaps. Used with their
defaults, a job can be retried forever, a panic leaves a job looking as if it still runs, and one database error
stops a worker for good. The rules below close each gap with a few lines, and each fix was tried.

### Which work uses what

| Work | How it runs | Why |
|---|---|---|
| Push notifications (#225) | saved job, one per notification and device, enqueued in the transaction that raises the alarm | must be sent even if the server stops right after the alarm; the job first checks that the alarm is still on |
| Webhooks (#230) | saved job, one per delivery, enqueued in the transaction of the change | same reason; retried with growing waits |
| Nightscout sync round (#210) | schedule piped into the queue, one at a time, no retries | the next round continues from the cursor, so a failed or missed round repairs itself |
| Nightscout import (#203) | plain task started by the owner | it already saves its own progress: run record, checkpoints, one run at a time. After a crash the owner resumes it. A saved job would be a second, competing record |
| Retention and clean-up (#546, old job rows) | daily schedule piped into the queue, and once at every start | it deletes everything older than a cutoff, so one run makes up for all missed ones |
| Disk space check (#555) | schedule piped into the queue | the last run and its result are visible |
| Alarm checks (#178) | plain task: after each new reading, and on a `tokio::time::interval` for "no data" alarms | must react at once; a missed check is replaced by the next one. Saving a row every minute would only cost disk writes |
| Failed sign-in counters | plain task, as built (`crates/t1scout/src/auth/failures.rs`) | the counters live in memory so that a failed sign-in never writes; a kill loses at most 15 minutes of counts, which was accepted |

To choose for new work:

1. Must it happen even if the server stops right after the request that caused it? Use a saved job.
2. Does it repeat every few minutes or less often, and should the owner see the last run? Use a piped schedule.
3. Otherwise, use a plain task.

### Rules for writing a job

**What a job does**

1. **Safe to repeat.** A job can run twice, even after it finished (result 1). Writes use natural keys or upserts.
   Calls to other servers carry a delivery id, so the receiver can drop a repeat.
2. **Ids only.** The job's data, its result and its error text hold ids, never health data or credentials. They stay in the
   database and in backups until clean-up.
3. **Normal writes.** A job writes through the core services in a `WriteTx` with the `system` actor, so it is audited.
4. **Short transactions.** At most 5 000 rows per transaction. Uploads wait while a job holds the write lock (result 5).
5. **Enqueue in the same transaction** as the change that causes the job, with
   `apalis_sqlite::queries::push_tasks(&mut *tx, …)`. A request enqueues one job or one small batch.

**Failures**

6. **Retries.** Every job type sets its own small `max_attempts` and a retry layer with
   `RetryPolicy::retries(max_attempts - 1).with_backoff(…)`. The waits happen in memory and occupy a worker slot, so
   they add up to a minute or two at most. Work that must wait longer enqueues a new job with a later `run_at`.
7. **One shared guard around every handler.** It returns `AbortError` when the attempt number is above `max_attempts`, and turns
   a panic into `AbortError` (`FutureExt::catch_unwind`). The job then ends as `Killed`. Don't rely on apalis's `catch_panic` layer for
   this: it leaves the row `Running` (result 4).
8. **Failures are logged by us.** apalis does not log a failed job. One `on_event` handler on the `Monitor` logs the worker, and the
   job's error as a fixed reason. Jobs that were given up are the rows with
   `status = 'Killed' OR (status = 'Failed' AND attempts >= max_attempts)`; a status page reads the same rows.

**Workers**

9. **All workers run under one `apalis` `Monitor`**, started after the port is bound, with `should_restart` returning true. A single failed
   database call ends a worker, and only the `Monitor` brings it back.
10. **One fixed worker name per queue, taken over at each start.** In the `before_start` hook, run
    `UPDATE Workers SET last_seen = 0 WHERE id = ?1`, and on a restart wait 1 second first. Without this, a restart
    within 30 seconds is refused. It is safe because only one server process uses the file.
11. **Poll every second** (`poll_with_strategy(Strategy::new().interval(…))`) and keep the 30 second heartbeat.
12. **Always set `.concurrency(n)`.** The default is unlimited. Schedules use 1.
13. **Shutdown.** `Monitor::run_with_signal` gets the HTTP server's signal and runs next to it, with
    `shutdown_timeout(SHUTDOWN_GRACE)`. Both finish before the last failed sign-in flush and `Store::close`. Long jobs
    stop at a transaction boundary when the worker is shutting down. The `Monitor` returns `Ok` even when the
    deadline cut a job off, so our code compares the time and logs it.

**Schedules**

14. **Always piped into the queue** (`CronScheduler::pipe_to`), never run directly: a direct schedule that overruns stops for good (result 3).
15. **Time zone.** A time of day the owner sees uses the site's time zone; everything else uses UTC.
16. **Missed runs are skipped.** Work that must catch up also enqueues one run at startup. A job does "everything
    since last time", never "the work of this tick".

**Tables and dependencies**

17. **Our migration creates the tables.** `Jobs` and `Workers` are copied from the crate's final schema. They are an exception
    to the STRICT and CHECK rules of ADR 0006, because the crate's queries expect its own types. A test compares our
    tables with the crate's. An upgrade that adds a crate migration needs a matching one of ours. Never call
    `SqliteStorage::setup`: it runs the crate's migrations and sets `synchronous = OFF`.
18. **Old rows.** Clean-up deletes finished jobs after a set age and given-up jobs after a longer one, in chunks. Never use the
    crate's `vacuum`: it runs a `VACUUM` of the whole database.
19. **Features.** `default-features = false` everywhere. `apalis`: `limit`, `retry`, `tracing`. `apalis-sqlite`:
    `json`, `migrate` (1.5.0 does not build without it). `apalis-cron`: `jiff`, `serde`. Not the default `cron` feature: it gets
    the clock changes wrong (result 9) and needs `chrono` and `chrono-tz`, which are unmaintained
    (RUSTSEC-2026-0543, RUSTSEC-2026-0555).

## The trial

The code is on the branch
[`spike/523-background-jobs-trial`](https://github.com/jozzi05/t1scout/tree/spike/523-background-jobs-trial), which is
never merged. It uses the real `Store::open`, migrations, router and `serve_with`, and generated data only.
`TRIAL-523.md` there holds the raw output of every number below. To run it again, with the output on a real disk (on a
RAM disk, flushing costs nothing):

```bash
scripts/trial-523.sh states  /path/on/disk/states    # behaviour, side by side, about 15 minutes
scripts/trial-523.sh latency /path/on/disk/latency   # timings, one after another, about 25 minutes
```

- **Versions:** `apalis`, `apalis-core` and `apalis-sqlite` 1.5.0, `apalis-cron` 1.6.0, `jiff-cron` 0.3.0, sqlx 0.9.
- **Database:** WAL with `synchronous = FULL`, as in production, so every commit is flushed to disk.
- **Machine:** AMD Ryzen 5 5600X (12 threads), 23 GB RAM, WSL2, ext4 on a virtual disk on an SSD, release build.
- **Load:** the machine was also compiling other branches. @@LOAD@@ Compare rows with each other; don't read them as
  absolute speed. A small home server or an SD card was not measured.
- **Runs:** behaviour was checked once per case unless a count is given. Those times are good to about a second.

## Results

### 1. Is a job run again after the server is killed?

Yes. How soon depends on the worker's name and heartbeat. The server was killed with SIGKILL during a job and
started again after 1 second, unless stated otherwise.

| Setup | The job runs again |
|---|---|
| Fixed name, taken over at start (rule 10) | **0.2 s** after the start, also when the clock was set back an hour |
| Fixed name, 30 s heartbeat (default) | after 29 s; until then every start fails |
| Fixed name, 5 s heartbeat | after 4 s; until then every start fails |
| Fixed name, 30 s heartbeat, restart after 35 s | 0.1 s after the start |
| New name at each start | after 60 s, and each start leaves a row in `Workers` |

**A finished job can run again too.** The result is saved shortly after the job ends. Killed within about 20 ms of its
last write, the job ran again in 9 of 10 tries; killed 50 ms later, in 1 of 10.

**A job that keeps killing the server is never given up.** With `max_attempts(3)` and a kill during every run, it
still ran a 4th, 5th and 6th time. The crate checks the limit only for jobs that failed, not for interrupted ones.
Rule 7 stops this: a job already at its limit ended as `Killed` without running.

### 2. Is a run made up if the server was off at the scheduled time?

No, it is skipped. With a tick every 2 seconds and a 7 second pause, no tick from the pause ran, either directly or piped.
The next run came at the next regular time. `apalis-cron` stores nothing. Rule 16 covers work that must catch up.

### 3. Can two runs of the same schedule overlap?

Yes, by default. Tick every second, job of 2.5 seconds, 12 seconds:

| Setup | Runs | At the same time | Result |
|---|---|---|---|
| Direct | 12 | 3 | overlap |
| Direct, concurrency 1 | 1 | 1 | **the worker stops with an error**: the next tick is already in the past |
| Piped into the queue | 12 | 3 | overlap |
| Piped into the queue, concurrency 1 | 5 | 1 | no overlap, nothing piles up; ticks during a run are skipped |

### 4. What happens when the retries are used up, and can the owner see it?

The row stays in `Jobs` as `Failed`, with the number of attempts and the last error.

| Setup | Runs | Waits between runs |
|---|---|---|
| `max_attempts(3)`, 2 retries | 3 | 18 ms, 18 ms |
| The same with backoff from 1 s | 3 | 1.0 s, 2.0 s |
| Defaults, no retry layer | 25 | 36–258 ms |

**The owner sees nothing by default.** apalis logged only that the worker started and stopped. Failures reach us as
events, which rule 8 logs.

**Panics.** Without protection, a panic ended the worker, and the next job was never run. With the crate's `catch_panic` layer the worker went on, but the row
stayed `Running`, so it would look active and run again at the next start. With the guard of rule 7 it ended as `Killed`.

**Database errors.** We held the write lock for 7 seconds, longer than the 5 second busy timeout. The worker stopped, and its running
job was cut off. Without a restart, the job never ran again. Under the `Monitor` with rule 10, it ran again 0.1 s after the lock was free.

### 5. How much do jobs slow down uploads?

@@Q5@@

### 6. Main database or a second file?

The main database. A job enqueued in a `WriteTx` is saved or rolled back together with the data (checked both ways).
@@Q6@@ A second file would give that up: SQLite does not commit atomically across attached files in WAL mode
([SQLite: ATTACH](https://www.sqlite.org/lang_attach.html)). @@Q6B@@

### 7. Do the crate's tables fit our migrations?

Not through the crate's own migrations. They fail after ours (`VersionMissing(1)`), and ours fail after them
(`VersionMissing(20220530084123)`), because both use the same bookkeeping table. One migration of ours with the
crate's final schema works. The comparison test found no difference in 37 items (columns, foreign keys, indexes), and a job
ran on it.

### 8. Do jobs stop within 8 seconds?

Yes, with the `Monitor`'s deadline. Time from the signal until the database is closed:

| Case | Time | The job |
|---|---|---|
| 2 s job running | 1.5 s | finished |
| 12 s job, 9 s in | 3.0 s | finished |
| Job finished 100 ms before | under 0.1 s | finished, not run again |
| 30 s job running | 8.0 s | cut off, ran again after the restart |
| 30 s job running, 40 s deadline | 29.6 s | finished; the container would have been killed |

Workers stop next to the HTTP server, not after it. After both, the last failed sign-in flush may take 1 more second. The worst
case is therefore about 9 seconds plus closing the database, just under Docker's 10.

### 9. Do schedules handle the clock changes?

Yes, with the `jiff` feature. Europe/Warsaw, 2027:

| Schedule | 28 March (02:00–03:00 missing) | 31 October (02:00–03:00 twice) |
|---|---|---|
| Daily 02:30, `jiff` | once, at 03:30 | once, at the second 02:30 |
| Daily 02:30, `cron` (the default feature) | **not run** | **run twice** |
| Hourly, both | every real hour | every real hour |

If the system clock jumps, a run comes early or late once, because the wait is computed when the previous run
fires. The crate compares stored times to the clock, so a clock set back also confuses its heartbeat check;
rule 10 covers that case (result 1).

### 10. Binary size, crates, licences

- **Size:** 13.06 MB → 14.09 MB (+1.03 MB, 7.9 %), without the embedded UI.
- **Crates:** 18 more in the Linux binary. One is a second version: `jiff` 0.2 next to our 1.x (with `jiff-core`).
- **`cargo deny check`:** passes (advisories, bans, licences, sources).
- **sqlx features:** `apalis-sqlite` also turns on SQLite's `deserialize`, `load-extension` and `unlock-notify`. We don't call
  them, and SQLite keeps extension loading off until a connection enables it.

### 11. What does an idle worker cost?

@@Q11@@

## Alternatives considered

| Option | Why not |
|---|---|
| Our own table and `tokio` tasks | No new crates, but we would write and maintain fetching, locking, retries, crash recovery and schedules with time zones. The gaps apalis leaves are a few lines each |
| `tokio-cron-scheduler` 0.15 | Schedules only, so we would still need a queue. It can store schedules in PostgreSQL or NATS, not in SQLite. Uses `chrono` and `chrono-tz` |
| `fang` 0.11 | Supports SQLite, but through sqlx 0.8 or Diesel. Two sqlx versions can't both link SQLite, so it can't share our database or transaction |
| `effectum` 0.7 | Built for SQLite, but through its own `rusqlite`, and has had no release since July 2024 |
| `sqlxmq`, `underway`, `backie`, `graphile_worker` | Need PostgreSQL |
| apalis with a second SQLite file | Loses saving a job together with its data. @@Q6C@@ |

## Consequences

- The shared part comes first, in its own PR (#524): crates, migration with its comparison test, `Monitor`, guard, logging
  and shutdown. Features then only add a handler and its settings.
- **Tests can't control the clock for workers.** apalis waits on its own timers and on SQLite's clock, not on tokio's, which paused tests
  control. Cutoffs, schedule times and retry waits can be tested without real waiting. Tests of a worker run in
  real time with short intervals, so #524 can't meet "tests don't wait for real time" completely.
- Each apalis upgrade is checked for new migrations and changed defaults.
- Revisit this decision if uploads become clearly slower on a small home server, or if the crate is no longer maintained.
  The table is ours, so our own worker could take over the saved jobs.
