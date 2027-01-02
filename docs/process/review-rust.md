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
   - Crypto only from well-vetted crates (RustCrypto, `ring`/`aws-lc-rs`), constant-time comparisons (`subtle`, or
     `Mac::verify` / `verify_slice` for RustCrypto MACs, which use `ctutils`),
     `OsRng`, and the hashing/encryption decisions in [auth.md](../api/auth.md) (D1–D4). An indexed equality lookup
     on an HMAC tag keyed with a secret held outside the database is allowed (no per-row verify loop); comparing a
     presented value with one stored value still uses `Mac::verify_slice` or `subtle`.
   - Error bodies don't leak internals; audit entries as required by [ADR 0003](../adr/0003-auth-and-audit.md).
   - Unauthenticated routes (`/healthz`, `/api/v1/status.json` where public, `/api/v3/version`) expose nothing
     derived from stored data: no last-write times, cursors, counts or sizes. Nightscout guards `lastModified` and
     v3 `status` behind authentication; t1scout is never more open than that.
   - Test doubles that accept credentials exist only under cfg(test); no credential-accepting stub is constructible in a release build.
   - A credential source behind a legacy flag is checked per request; a value from a disabled source counts as a failed credential.
2. **Architecture**
   - Fits the ADRs and the existing modules; layering HTTP ↔ domain ↔ storage.
   - One error type per module, converted to HTTP in one place (`IntoResponse`).
   - Small public surface; no trait with a single implementation; no configuration nobody asked for.
   - Each piece in the plan names the std feature, framework feature or crate that does it. Custom code needs a
     written reason (which crates were checked, why they don't fit). A hand-rolled piece an existing crate covers is
     a major (examples: HTTP accept loops, forwarding-header parsing, request tracing, id/clock/retry helpers).
   - The Nightscout behaviour in [docs/api/](../api/) is covered, including its quirks.
   - A parser or service that fixes the ORDER BY of client reads lists the resulting statement shapes for the surveyed hot client queries, and the plan shows (or measures) that each is index-ordered top-N.
   - When Nightscout's behaviour comes from a dependency, cite the exact artefact the pinned Nightscout installs (npm tarball version and integrity), not a repository head.
   - Layering as in [ADR 0006](../adr/0006-storage-schema.md) §1: `t1scout-core` never depends on
     `t1scout-nightscout`; the Nightscout layer reaches core tables only through core services and runs SQL only on
     `ns_*` tables; repositories stay private to the core.
   - Storage integrity: `STRICT` tables, real column types with `CHECK`s, foreign keys with `ON DELETE CASCADE`
     for child and `ns_*` rows, and one `BEGIN IMMEDIATE` transaction for the core row, its `ns_*` rows, the clock
     tick and the audit entry. A delete-by-filter commits chunks of at most `MAX_DELETE_ROWS` (5 000), each in
     its own transaction with one audit entry for that chunk's count; partial progress matches MongoDB
     `deleteMany`.
   - Per-request database work is O(1) statements for bookkeeping (clock, audit); per-document statements only for
     the documents themselves, batched where the driver allows.
   - The 512-bind cap (ADR 0006 §7) applies to client-driven queries; server-built batch writes use
     `WRITE_BINDS_PER_STATEMENT`.
   - Every SQL `CHECK` is also enforced in Rust before the write (types or the service); a `CHECK` violation is a bug
     (500), never the 400 path.
   - Index only what a query in this PR uses; later PRs add their indexes in their own migration.
   - New migrations are named `YYYYMMDDHHMMSS_<name>.sql` with the UTC creation time from
     `date -u +%Y%m%d%H%M%S` (`sqlx migrate add --timestamp` is an alternative). They are never renamed on rebase.
     Numbered files 0001–0030 (0029 unused) stay as they are. A migration must not depend on another unmerged
     migration: two PRs merged in different order can apply in different orders on different databases.
   - One-column presence and child tables (`parent_id` primary key, no other columns) are `STRICT, WITHOUT ROWID`, so the primary key is the only b-tree.
   - Values that become HTTP headers (dates, ETags) are range-checked before formatting; header formatting never
     panics.
   - Unknown fields go only into `extra`, with the size, depth and key caps of ADR 0006 §7; nothing filters, sorts
     or indexes on `extra`, except a recorded full-document copy (devicestatus `original`, KD-42), which has the
     same no-filter/sort/index rule and its own cap.
   - Expected results of every cast and normalisation rule come from the Nightscout spec and compatibility cases,
     never from what a library happens to do.
   - A value whose meaning depends on a mutable setting (e.g. a glucose value without `units`) is pinned when it is
     written, never resolved when it is read.
   - For a collection Nightscout stores without a schema, each typed column names the client, compat dataset row or
     spec case that reads, writes or filters it; everything else goes to `extra` (or, for a collection with a
     recorded full-document copy such as devicestatus `original`, KD-42, stays only in that copy, which has the
     same no-filter/sort/index rule and its own cap); a type rejection, or a recorded NULL-on-mismatch rule such as
     KD-39, is a listed known difference.
   - For a schemaless collection, import of a value that fails its typed cast is either “field dropped and reported”
     or “document skipped”, as the collection KD states (food: KD-78, field dropped).
   - Building blocks ahead of their caller: `expect(dead_code)` does not cover unused re-exports.
3. **Dependencies:** each new crate justified, maintained, at its **latest stable version** (an older one only with a
   written reason next to it), licence allowed by `deny.toml`, minimal features
   (`default-features = false` where sensible).
4. **Tests:** the plan lists them: success, validation errors, permission failures, the compatibility case IDs from
   `docs/api/`, edge cases.
   Each test checks behaviour we own (see **Tests** in the code review below), not a library's.

## Code review (before merge)

Run first; any failure blocks:

```bash
mise run lint:server   # rustfmt check, clippy -D warnings, cargo-deny
mise run test:server
```

Set Cargo's own lints, including `unused_dependencies`, to `deny` in `[workspace.lints.cargo]`.
Clippy's `-D warnings` does not cover them.

**Libraries first:** no hand-written code for what std, the framework or a maintained crate already does, and no
handling of edge cases the product does not face. Either is a major, with the replacement or the cut named.

**Single-user scope:** no warn-once latches, rate-limit state, hop caps or settings nobody asked for; log per occurrence at the right level instead.

**Errors**
- No `unwrap`, `expect`, `panic!`, panicking indexing or truncating `as` outside tests (clippy enforces this;
  `#[allow]` needs a `reason`). Start-up code may fail with a clear message.
- Start-up errors print the full `source()` chain.
- Typed errors with `thiserror`. A wrapped parse error is a field named `reason`, shown in the message and not
  exposed as `source()`, so error-chain reporters don't print it twice.
- CLI and environment variable parsing uses `clap`'s error, not a hand-written enum; secret settings are the
  exception (next bullets).
- Error formats match what Nightscout clients expect (`docs/api/`). No swallowed `Result`s.
- Messages may include the offending value only for non-secret settings; secrets are never echoed.
- `clap` prints invalid values in parse errors and `hide_env_values` only affects help, so secret settings use an
  infallible value parser into a `secrecy` type (or a plain `String` wrapped right after parsing), are refused on
  the command line, and are validated after parsing by a module error that names the variable only, never the
  value.

**Async**
- No blocking calls in async code (std file I/O, `std::thread::sleep`, CPU-heavy loops, blocking SQLite): use
  tokio equivalents or `spawn_blocking`.
- Parsing or validating request bodies larger than a few hundred KiB is CPU-heavy: do it in `spawn_blocking`.
- No std lock guard held across `.await`; no lock held while calling the database. One exception: a rare admin
  write (a settings or flags change, not a request path) that must update an in-memory cache in commit order may
  hold an async lock across its database call. The field's doc comment says so and names the writer.
- A cache updated after a commit must not miss the update when the caller is cancelled: do the commit and the
  cache update in one spawned task (or another step a dropped future can't interrupt), and test it.
- Spawned tasks are owned and tied to shutdown; their errors are logged.
- Timeouts on outbound requests and long operations.
- State set on a pooled connection for one call (progress handler, hooks, pragmas) is reset in the pool's
  `after_release`, because a dropped future skips in-function cleanup.

**Storage**
- Bound parameters only, never `format!` values into SQL; SQL text may be built only from fixed identifiers and
  integer constants; allow-listed dynamic fields.
- Varying-length batch statements are cached (persistent) only when the chunk is full.
- EXPLAIN tests plan the statement as executed (a full chunk and a partial chunk well below the table's row count)
  on a populated table, with and without `ANALYZE` statistics; a batched `UPDATE … FROM <list>` also pins the
  target's key with `<pk> IN (SELECT … FROM <list>)`. Plan the text the production builder produces, never a copy;
  assert on prefixes, not exact text. Point and set lookups: `SEARCH <t> …` only. Ordered top-N reads
  (`ORDER BY … LIMIT`): `SCAN <t> USING [COVERING] INDEX <the intended index>` is allowed only when every
  WHERE term is served by that index (equality prefix or the partial-index predicate), so the scan stops after N rows;
  no `USE TEMP B-TREE FOR ORDER BY`. `USE TEMP B-TREE FOR ORDER BY` is allowed only when the sorted input is bounded
  by an equality SEARCH on one key value (a tie set) or by a range SEARCH on the filtered column, when the client
  chose that range and the plan states the bound. A whole-table sort is allowed on a rare write or maintenance path
  with no surveyed client when the plan records the measured time at 10x the expected table size and the EXPLAIN
  test asserts and comments the accepted plan.
- A batched write whose affected-row count must equal the batch checks it in release builds and returns an error; a
  `debug_assert!` alone lets a partial write commit.
- One-column presence and child tables (`parent_id` primary key, no other columns) are `STRICT, WITHOUT ROWID`, so the
  primary key is the only b-tree.
- SQLite's `length()` counts characters before the first NUL: write non-empty checks as `x <> ''`, not
  `length(x) >= 1`. SQL expressions that must agree with Rust (generated columns, `length()`, GLOB/LIKE, substr)
  must be NUL-safe; their parity test includes an embedded NUL.
- Transactions for multi-step writes; write transactions on SQLite use `BEGIN IMMEDIATE`.
- A read that loads a parent and its child rows in several statements runs in one read transaction (snapshot).
- Child tables with a composite PK are WITHOUT ROWID unless they hold large rows; the PK prefix is the FK index.
- Bookkeeping per write request (clock reservation, audit entry) is a constant number of statements, not one per
  document. The audit row is written by `WriteTx` at commit from the recorded change events; core functions
  don't insert audit rows themselves. The one exception is a migration import: its transactions are marked with
  `WriteTx::set_import_audit`, which writes the run's single `import` entry with its first write and no `write`
  rows (ADR 0003).
- The binary embeds the workspace-root `migrations/` once with `sqlx::migrate!("../../migrations")`.
  Every crate that embeds it sets `cargo:rerun-if-changed=../../migrations` in `build.rs`.
  Migrations are additive and never edited after merge.
- No `-- no-transaction` migrations: recognising an unfinished upgrade (ADR 0006) relies on each file committing with
  its bookkeeping row.
- Automatic removal of backups or copies is tested after repeated failures followed by a success; the last copy the
  previous version can open is never removed.
- Tables referenced by foreign keys can't be rebuilt safely in a migration (PRAGMA foreign_keys does nothing inside
  sqlx's migration transaction, and DROP TABLE fires ON DELETE actions on children). Design parent tables so later
  changes are nullable or defaulted ADD COLUMNs or new child tables; a CHECK change on a parent is a design-review
  blocker.
- Files the server creates in the data directory are owner-only (`0700` dirs, `0600` files).
- Indexes for the queries clients run constantly; timestamps in UTC with millisecond precision as Nightscout does.
- Dynamic SQL (`QueryBuilder::push`) only pushes string literals and `Column` names; every value goes through
  `push_bind`. Filter fields come from the collection's allow-list; anything else answers 400.
- User regexes are compiled with `regex` in Rust and rejected with a 400 before any SQL runs.
- Constructs the `regex` crate accepts with a different meaning than MongoDB's PCRE (possessive quantifiers, `(?R)`) are rejected too, and the reject list is tested.
- A per-request cap on slow per-item work (regex compiles) is charged before the first item's work, not counted afterwards.
- Statements built from client filters are not persistent (`.persistent(false)`) and run under a progress-handler deadline.
- Keyset keys end in a unique column (the core `id`) and their predicates handle NULLs in the sort's NULL order,
  so ties and NULLs never drop or repeat a row.
- Large list responses are keyset-paged; no pooled connection is held across client I/O (release it before
  writing the page out).
- A streamed response that fails after the first byte is aborted, never completed as valid JSON.
- Sanitising leaves strings without markup byte for byte unchanged (Nightscout's purifier condition, ADR 0006 §3).

**HTTP (axum)**
- Extractors parse into explicitly typed structs; router-level body limit; caps on `count` and similar.
- Header values (HTTP dates, ETags) are range-checked before formatting; formatting never panics (an out-of-range
  value gives no header). HTTP dates use `http_date::last_modified`.
- Permission check per route. Unknown Nightscout fields preserved only where Nightscout preserves them, with a cap.
- Request spans record method, matched path and request id, never query strings (clients send `?token=` and
  `?secret=`) or headers.
- Server plumbing comes from libraries, not hand-written code: `axum-server` for the accept loop, header-read
  timeout and graceful shutdown; `tower-http` `TraceLayer` (with our `make_span_with`) and request-id layers for
  logging. Never `DefaultMakeSpan`: it logs the raw URI.
- Client IP: read the `ResolvedClientIp` extension, never a forwarding header directly. It comes from
  `axum-client-ip` with the `T1SCOUT_CLIENT_IP_SOURCE` setting and falls back to the TCP peer, so a missing or
  bad header never fails a request.
- The auth extractor is the first handler argument (its 401 comes before any extractor 400). Where the spec puts 403 (v3) or 401 (v1) before a query/path 400, take `Query`/`Path` as `Result<_, _Rejection>` and call `require*` first. Follow the v3-common-046 order table.

**Types and logging**
- Newtypes or enums where they prevent mistakes (mg/dL vs mmol/L, epoch ms vs s, ids); minimal `pub`; no `unsafe`.
- `tracing` without credentials or health values; `error` for failures needing attention, `warn` for client
  mistakes worth noticing, `debug` for detail.

**Tests**
- Handlers through the router (`tower::ServiceExt::oneshot`), including validation and permission failures.
- Domain logic unit-tested without I/O; deterministic (fixed clock and ids, no sleeps).
- The compatibility cases named in the issue.
- Test the behaviour we own: our defaults, environment variable names, error mapping, status and exit codes. Don't
  re-test library internals (clap parsing a `u16`, sqlx detecting a changed migration, a tower layer setting a header).
  Keep one end-to-end check per library guarantee we rely on; when touching an area, remove duplicates of it.

**Dependencies:** justified, latest stable versions (crates, toolchain and tools in `mise.toml`; an older version only
with a written reason), minimal features, `cargo-deny` clean, `Cargo.lock` changes match `Cargo.toml`.

## Verdict

Findings are `blocker`, `major` or `minor`, each with a location and a concrete fix. A change is accepted only with
no blockers and no majors.
