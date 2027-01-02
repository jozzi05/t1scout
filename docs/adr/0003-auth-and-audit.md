# ADR 0003: Authentication and audit log

- Status: accepted
- Date: 2026-12-12

## Context

Nightscout authenticates with a shared `API_SECRET` (sent as a SHA1 hash) and access tokens, often passed in
query strings, and is publicly readable by default. Clients depend on this, so it has to keep working,
but it shouldn't be the default for people.

## Decision

- **People sign in with passkeys** (no third party needed) or **GitHub**, set up in one click via
  GitHub's app manifest flow. Generic OIDC may come later.
- **Devices use scoped, revocable tokens**, stored hashed, one per device.
- **Legacy `API_SECRET` still works** for compatibility, with a minimum length of 32 characters
  (Nightscout: 12), a built-in generator, a permanent warning in the UI, and a one-click path to
  replace it with device tokens. It can be turned off.
- **Reads require authentication by default.** Public read access is opt-in.
- **Audit log:** append-only record of every write, sign-in, token and settings change, and import.
  Logging of reads is opt-in (followers poll every minute, which would flood the log).
  A v1 permission denial is a 401 (`docs/api/auth.md` auth-v1-005) and is therefore stored as an
  anonymous failed authentication, the same as a bad credential.
- Constant-time secret comparison, rate limiting on auth endpoints.

## Consequences

Existing clients keep working unchanged, while new setups default to strong auth and a full change history.

## Amendment (2026-12-19): legacy credentials and migration

Decided with the auth spec ([docs/api/auth.md](../api/auth.md#decisions), D1–D4):

- **Principle:** legacy API surfaces may be weaker than t1scout's own standard, but never weaker than Nightscout,
  and legacy credentials are always visible and easy to replace.
- Imported credentials below the standard (e.g. a 12–31 character secret, re-derived Nightscout access tokens) are
  accepted as **legacy** and expire after 90 days, with notifications and built-in rotation (replacement plus a
  chosen overlap; "expire now" for compromised credentials). New secrets need 32+ characters.
- Credentials are stored as **keyed hashes** (HMAC with a key outside the database). Exception to "stored hashed":
  migrated tokens and tokens created through the v2 authorization API also keep an encrypted copy, because AAPS
  client control reads tokens back from `GET /api/v2/authorization/subjects`. Reads of that copy are admin-only
  and audited. Tokens created in the t1scout UI are hashed only and shown once.
- The database is the source of truth for the secret; `API_SECRET` / `API_SECRET_FILE` only bootstrap it. Recovery
  is a host command, not an environment switch. Keys and the JWT signing key live outside the database.
- **No default roles.** Migration adds the source site's default roles to migrated subjects explicitly. The
  permission model is [ADR 0005](0005-roles-and-permissions.md).

## Amendment (2026-12-29): role, token and settings audit entries

Creating, changing or deleting a role, creating a token, assigning a role to a token, and changing a
legacy API switch each write one `audit_log` row in the same `WriteTx` as the change.
`WriteTx::commit` inserts that row. A write that changes nothing (duplicate role name, missing role,
legacy switch already at the requested value) leaves no row.

The actor is the request caller (`token` with the token id, `api_secret`, or `anonymous`) and the
client IP from `ResolvedClientIp`. Collection writes still leave `target` NULL. `assign_role` stores
the role id as 32 lowercase hex characters in `target`. A legacy-flag change stores the switch id.
`ns_legacy_flags.changed_by` is the actor kind, or `token:<32 hex>` for a token.

Permission strings, role notes, token names and presented secrets are not stored. Failed
authentication is not written on the request path; it is aggregated as described in the
[amendment of 2027-01-02](#amendment-2027-01-02-failed-authentication-audit-entries).

Storing the secret on first start writes one `secret_enable` row with actor `system` and no subject
or target; if the audit write fails startup stops with nothing stored and a restart retries.
The host command `t1scout admin reset-secret` writes one `reset_secret` row with actor `system`, no subject or
target.

Writes that need several audited changes in one transaction (token + roles in one step)
must choose between one composite entry or several rows in one multi-row insert when they are
designed.

A migration import records **one composite `import` entry per run** (count 1, target
`run <id> <source>`, the run's actor and client IP), committed with the run's first transaction
that writes a document, so imported data is never committed without its entry. A run that wrote
nothing records the entry when it ends, except a quiet sync round, which records none; a run that
crashed before its first write gets its entry when it is recovered, with the actor stored on the
run and no client IP. The run's batches write no per-batch `write` rows; the run record the entry
names holds its result and counts.

## Amendment (2026-12-31): access tokens (#146)

- Creating a token with its roles is one `WriteTx` that writes several audit rows with **one multi-row INSERT**:
  `insert_token`, then one `assign_role` per role (target = role id), all with the same `at`. This settles the
  choice left open above for "token + roles in one step"; a composite entry would lose which roles were granted.
  Other writes keep exactly one explicit entry.
- Writes made by host commands (no request) use actor `system` with no client IP, like `secret_enable`.
- Revoking a token deletes it (secret row and assignments cascade) and writes one `revoke_token` row. There is no
  `revoked_at`; the resolver reads the database on every request, so the next request is refused.
- Access tokens are stored as HMAC tags of the secret part and of the token's SHA-1 (table `token_secrets`) and found
  by an indexed equality lookup on the tag. That is allowed for HMAC tags keyed with a secret held outside the
  database; comparing a presented value with one stored value still uses a constant-time compare.

## Amendment (2027-01-02): failed-authentication audit entries

Failed authentication is counted in memory and written to `audit_log` in batches. A failed request
only adds 1 to a counter: it never opens a write transaction, so a client without credentials cannot
cause one database write per request.

| Column | Value |
|---|---|
| `action` | `auth_failed` |
| actor | `anonymous`, also when the refused caller held a valid token and when a request with a failed secret was served under a valid token: the row says that an address failed, not who it was |
| `client_ip` | the client address from `ResolvedClientIp`: an IPv4 address, or the /64 network address of an IPv6 client; NULL for the overflow group (below) |
| `target` | the kind: `api_secret`, `token` or `denied` |
| `count` | failed attempts of that kind from that address in the window |
| `first_at`, `last_at` | time of the first and the last of those attempts (epoch ms); NULL on every other action |
| `at` | when the window was written |

There is one row per address and kind per **15-minute window**, and all rows of a window are written
in one transaction with one multi-row insert. A window without failed attempts writes nothing.

**What counts.** One request counts once.

- `api_secret`: a v1 request whose API secret slot held a value that neither matched the API secret
  nor resolved as an access token. This includes the right secret sent through a source that is
  turned off. The secret is checked first, so a request with a wrong secret and a wrong token is
  `api_secret`. It also counts when a valid token in another place resolved the request (#547): the
  request is still served under that token, answered and permitted exactly as without the secret, so
  guessing the secret behind a valid token leaves a row. Once a bearer JWT resolved, the secret slot
  is not tried as an access token (auth-secret-010), so an access token there counts as a failed
  secret.
- `token`: a v1 request with a token or JWT that does not resolve and no secret, and a v3 request
  whose bearer value does not resolve or whose `Authorization` header is unusable (sent twice,
  oversized, or not printable ASCII).
- `denied`: a v1 request answered 401 for lack of permission without a bad credential, that is with
  no credential at all or with a valid one that lacks the permission, and no failed secret. This is
  the permission denial the Decision section stores as a failed authentication.
- `GET /api/v1/verifyauth` with a bad credential counts although it answers 200, and so does a refused
  Socket.IO CONNECT. A wrong secret next to a valid token counts there too, also on a CONNECT that is
  accepted under the token.

Not counted: a request without any credential that is allowed; a v3 request without a bearer
credential (no `Authorization`, or one that is not `Bearer <value>`); a v3 403, which is an
authenticated token without the permission; a storage failure (500). One known limit: a
credential sent to a path no route serves (an unknown path or a legacy route that is turned off) is
never looked at.

**Nothing of the presented credential is stored or logged:** no value, digest, prefix or length. The
counter is keyed by address and kind only.

**A disabled credential source is logged once per window.** A secret sent through a source that is
turned off (`api-secret.header`, `api-secret.query`) logs `legacy credential source is disabled` at
`warn` the first time per source and client address in a window, and at `debug` after that, so a
follower that polls every few seconds gives one warning per 15 minutes instead of one per request.
The line carries the flag id and the request's client address, never the value. The addresses
already warned about live in the same window as the counter: they use the same grouping and cap
(256 entries, then one shared entry per source) and are cleared when the window is written, or at
restart. Counting is unchanged (see **What counts**); only the log is quieter.

**Bounds.** At most 256 groups with an address are kept per window. Attempts from further addresses
are not dropped: they are counted in one overflow group per kind, stored with `client_ip` NULL, and
the server logs one warning for that window. So a window writes at most 259 rows, and memory stays
fixed at about 25 KiB. IPv6 clients are grouped by /64 so that a host rotating addresses inside its
network uses one group; a client with a larger prefix can still fill the groups, which is what the
cap is for. Worst case, with the groups full in every window, is about 25 000 rows or 2 MB a day,
close to 800 MB a year under a sustained attack. The rate is bounded but the total is not:
`audit_log` is insert-only, so retention is a later change.

**What can be lost.** Counts live in memory until their window ends. A graceful stop writes the open
window after the server stopped and before the database closes, waiting at most 1 second. Lost are:

- the open window (up to 15 minutes) on a crash, a kill, or a stop that runs past the container's
  stop timeout;
- a window whose write fails, for example while the database is locked or the disk is full. It is
  logged with the number of groups and attempts and not retried, so memory does not depend on how
  long the database stays unavailable;
- at shutdown, a write that does not finish within the 1 second, and attempts on connections that are
  still being closed after the grace period.

Behind a reverse proxy the client address is only meaningful with `T1SCOUT_CLIENT_IP_SOURCE` set;
without it every attempt is recorded under the proxy's address, and a disabled source warns once per
window for all clients together.

Blocking or slowing down clients that keep failing is a separate decision (rate limiting, above).
