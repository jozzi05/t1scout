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
- Constant-time secret comparison, rate limiting on auth endpoints.

## Consequences

Existing clients keep working unchanged, while new setups default to strong auth and a full change history.
