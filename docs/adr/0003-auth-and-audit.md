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
authentication is not written on the request path; aggregation is a later change.

Storing the secret on first start writes one `secret_enable` row with actor `system` and no subject
or target; if the audit write fails startup stops with nothing stored and a restart retries.

Writes that need several audited changes in one transaction (token + roles in one step,
migration import) must choose between one composite entry or several rows in one multi-row
insert when they are designed.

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
