---
name: review-rust
description: Review of Rust changes in t1scout (axum, tokio, sqlx, SQLite) - error handling, async pitfalls, sqlx usage, handler structure, tests, logging. Run on every PR that touches Rust code, in addition to review-pr, review-architecture and review-security.
---

# Review: Rust (axum, tokio, sqlx)

Run the checks yourself in the PR's worktree before reading the diff:

```bash
mise run lint:server   # rustfmt check, clippy -D warnings, cargo-deny
mise run test:server
```

Any failure is a blocker. Then go through the checklist.

## Checklist

**Errors**
- [ ] No `unwrap()`, `expect()`, `panic!`, indexing that can panic, or `as` casts that can truncate, in code
      reachable from a request or background task. Allowed in tests and in start-up code with a clear message.
- [ ] Errors are typed (`thiserror`) per module and converted to HTTP responses in one place (`IntoResponse`
      for the app error type). Handlers return `Result<_, AppError>`; no ad-hoc status codes scattered around.
- [ ] Error responses match the Nightscout format clients expect (see `docs/api/`) and don't leak internals.
- [ ] `?` with context where it helps diagnosis; no swallowed errors (`let _ = …` on a `Result` needs a comment).

**Async and concurrency**
- [ ] No blocking calls in async code (std file I/O, `std::thread::sleep`, CPU-heavy loops, blocking SQLite);
      use tokio equivalents or `spawn_blocking`.
- [ ] No `std::sync::Mutex`/`RwLock` guard held across `.await`; no lock held while calling the database.
- [ ] Spawned tasks are owned: their `JoinHandle` is kept or the task is tied to shutdown; errors are logged.
- [ ] Timeouts on outbound requests and long operations.

**sqlx and storage**
- [ ] Queries use the checked macros (`query!`, `query_as!`) or `QueryBuilder` with bound values; never `format!` SQL.
- [ ] Dynamic sorting/filtering (Nightscout `find[...]`) maps field names through an explicit allow-list.
- [ ] Multi-statement writes that must be atomic run in a transaction.
- [ ] Migrations are additive and reversible where practical; never edit a migration that has been merged.
- [ ] Indexes exist for the queries clients run constantly (entries by date, treatments by created_at).
- [ ] Timestamps stored in UTC with millisecond precision, matching Nightscout semantics (`date`, `mills`).

**Handlers (axum)**
- [ ] Extractors do the parsing; input structs use `serde` with explicit types, limits enforced
      (body size limit on the router, `count` caps, string lengths).
- [ ] Permission check is explicit per route (extractor or layer), not inferred.
- [ ] Unknown Nightscout fields are preserved where Nightscout preserves them (`#[serde(flatten)]` map), with a size cap.

**Types and API**
- [ ] Domain types use newtypes/enums where they prevent mistakes (e.g. mg/dL vs mmol/L, epoch ms vs seconds).
- [ ] `pub` only where another module needs it; modules expose a small surface.
- [ ] No `unsafe`. No `#[allow(clippy::…)]` without a comment explaining why.

**Logging (`tracing`)**
- [ ] Spans/fields identify requests without logging secrets, tokens, query strings with credentials, or health values.
- [ ] Levels: `error` for failures needing attention, `warn` for client mistakes worth noticing, `debug` for detail.

**Tests**
- [ ] Handlers tested through the router (`tower::ServiceExt::oneshot`) against an in-memory/temp SQLite,
      covering success, validation errors and permission failures.
- [ ] Domain logic has unit tests without I/O.
- [ ] Tests are deterministic: fixed clocks/IDs where behaviour depends on them; no sleeps.

**Dependencies**
- [ ] New crates justified (see review-architecture), minimal features enabled (`default-features = false` where sensible),
      pass `cargo-deny`.

## Output

```
## review-rust: <verdict>

Ran: mise run lint:server (<result>), mise run test:server (<result>)

Findings (most severe first):
1. [blocker] path:line - <problem>. Fix: <concrete suggestion>.
```

Severities and verdict as in review-pr: approve only with no blockers or majors.

## Example finding

> 1. [blocker] crates/t1scout/src/http/v1/entries.rs:57 - `let count: usize = params.count.parse().unwrap();`
> panics on `?count=abc`, taking down the request task and returning an empty 500. Fix: make `count` an
> `Option<u32>` in the `Query` struct so axum rejects invalid input with 400, then cap it with `min(MAX_COUNT)`;
> add tests for `count=abc` and `count=999999`.
