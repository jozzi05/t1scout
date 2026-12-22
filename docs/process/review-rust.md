# Review standard: Rust

Every change to `crates/`, `migrations/`, `Cargo.toml`, `Cargo.lock` or `deny.toml` is reviewed against this document
twice: **the plan before work starts** (design review) and **the code before merge** (code review). Changes that
touch the standard itself update this file in the same pull request.

t1scout stores health data and is exposed to the internet by many self-hosters. Treat every request as hostile.

## Design review (before code)

The plan names the modules, types, data flow, new crates and tests. Check:

1. **Security**
   - Who can call it, with which credential, and what input they control.
   - Input limits: body size, `count` caps, string lengths, no unbounded collections built from input.
   - Authorization is explicit per route (extractor or layer), never inferred.
   - SQL only with bound parameters; dynamic fields (Nightscout `find[...]`, sort) map through an allow-list.
   - Timeouts, caps and backpressure against denial of service.
   - Secrets wrapped (`secrecy`, `zeroize`) and never logged.
   - Crypto only from well-vetted crates (RustCrypto, `ring`/`aws-lc-rs`), constant-time comparisons (`subtle`),
     `OsRng`, and the hashing/encryption decisions in [auth.md](../api/auth.md) (D1–D4).
   - Error bodies don't leak internals; audit entries as required by [ADR 0003](../adr/0003-auth-and-audit.md).
2. **Architecture**
   - Fits the ADRs and the existing modules; layering HTTP ↔ domain ↔ storage.
   - One error type per module, converted to HTTP in one place (`IntoResponse`).
   - Small public surface; no trait with a single implementation; no configuration nobody asked for.
   - The Nightscout behaviour in [docs/api/](../api/) is covered, including its quirks.
3. **Dependencies:** each new crate justified, maintained, at its **latest stable version** (an older one only with a
   written reason next to it), licence allowed by `deny.toml`, minimal features
   (`default-features = false` where sensible).
4. **Tests:** the plan lists them: success, validation errors, permission failures, the compatibility case IDs from
   `docs/api/`, edge cases.

## Code review (before merge)

Run first; any failure blocks:

```bash
mise run lint:server   # rustfmt check, clippy -D warnings, cargo-deny
mise run test:server
```

Set Cargo's own lints, including `unused_dependencies`, to `deny` in `[workspace.lints.cargo]`.
Clippy's `-D warnings` does not cover them.

**Errors**
- No `unwrap`, `expect`, `panic!`, panicking indexing or truncating `as` outside tests (clippy enforces this;
  `#[allow]` needs a `reason`). Start-up code may fail with a clear message.
- Start-up errors print the full `source()` chain.
- Typed errors with `thiserror`. A wrapped parse error is a field named `reason`, shown in the message and not
  exposed as `source()`, so error-chain reporters don't print it twice.
- CLI and environment variable parsing uses `clap`'s error, not a hand-written enum.
- Error formats match what Nightscout clients expect (`docs/api/`). No swallowed `Result`s.
- Messages may include the offending value only for non-secret settings; secrets are never echoed.
- `clap` prints invalid values in parse errors and `hide_env_values` only affects help, so secret settings are
  parsed as plain strings, wrapped in `secrecy`, and validated after parsing with an error that never echoes the
  value.

**Async**
- No blocking calls in async code (std file I/O, `std::thread::sleep`, CPU-heavy loops, blocking SQLite): use
  tokio equivalents or `spawn_blocking`.
- No std lock guard held across `.await`; no lock held while calling the database.
- Spawned tasks are owned and tied to shutdown; their errors are logged.
- Timeouts on outbound requests and long operations.

**Storage**
- Bound parameters only, never `format!` SQL; allow-listed dynamic fields.
- Transactions for multi-step writes; write transactions on SQLite use `BEGIN IMMEDIATE`.
- The binary embeds the workspace-root `migrations/` once with `sqlx::migrate!("../../migrations")`.
  Every crate that embeds it sets `cargo:rerun-if-changed=../../migrations` in `build.rs`.
  Migrations are additive and never edited after merge.
- Files the server creates in the data directory are owner-only (`0700` dirs, `0600` files).
- Indexes for the queries clients run constantly; timestamps in UTC with millisecond precision as Nightscout does.

**HTTP (axum)**
- Extractors parse into explicitly typed structs; router-level body limit; caps on `count` and similar.
- Permission check per route. Unknown Nightscout fields preserved only where Nightscout preserves them, with a cap.
- Request spans record method, matched path and request id, never query strings (clients send `?token=` and
  `?secret=`) or headers.

**Types and logging**
- Newtypes or enums where they prevent mistakes (mg/dL vs mmol/L, epoch ms vs s, ids); minimal `pub`; no `unsafe`.
- `tracing` without credentials or health values; `error` for failures needing attention, `warn` for client
  mistakes worth noticing, `debug` for detail.

**Tests**
- Handlers through the router (`tower::ServiceExt::oneshot`), including validation and permission failures.
- Domain logic unit-tested without I/O; deterministic (fixed clock and ids, no sleeps).
- The compatibility cases named in the issue.

**Dependencies:** justified, latest stable versions (crates, toolchain and tools in `mise.toml`; an older version only
with a written reason), minimal features, `cargo-deny` clean, `Cargo.lock` changes match `Cargo.toml`.

## Verdict

Findings are `blocker`, `major` or `minor`, each with a location and a concrete fix. A change is accepted only with
no blockers and no majors.
