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

## Amendment (2026-12-20): keep `/pebble` and `/api/v2/properties`

The client survey of watch faces and complications (issue #67, [docs/api/clients/](../api/clients/README.md))
found current users of `/pebble`, which this ADR named as an example of an endpoint to drop:

- **`GET /pebble` is kept.** It is the main read of GlucoDataHandler (Wear OS complications) and of the Glance
  Fitbit face, and the only read of the cgm-pebble face; urchin uses it optionally. t1scout implements the fields
  these clients read (see the survey's recommendation), not the raw-BG and bolus-wizard extras.
- **`GET /api/v2/properties` is kept**, with a subset of keys. Nightguard, Glance and nsfitbit read it, all as
  optional data with every key checked, so missing keys only hide a field. This already follows from "v1 and v2
  only where real clients use them"; it is listed here so the scope is explicit.

The rule "old endpoints with no known current users are dropped" is unchanged. `/pebble` no longer serves as its
example.
