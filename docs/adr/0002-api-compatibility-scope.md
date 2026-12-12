# ADR 0002: API compatibility scope

- Status: accepted
- Date: 2026-12-12

## Context

"Drop-in replacement" means existing uploaders and followers work with only a URL change. Nightscout exposes
API v1, v2 and v3. AAPS uses v3; most other clients (xDrip+, Loop, Trio, Juggluco, Nightguard, …) use v1;
v3 authentication itself obtains its JWT from a v2 endpoint.

## Decision

- Implement **API v3 fully**.
- Implement **v1 and v2 only where real clients use them**. The surface is decided by a survey of client
  source code (milestone M1), recorded in `docs/api/`.
- Old endpoints with no known current users (e.g. `/pebble`) are dropped.
- The legacy surface (v1, v2, `api-secret`) can be disabled with a setting for users whose clients are all on v3.
- Compatibility is verified by running the same cases against a pinned real Nightscout and t1scout in CI.

## Consequences

Clients keep working, while the code we carry stays as small as real usage allows.
