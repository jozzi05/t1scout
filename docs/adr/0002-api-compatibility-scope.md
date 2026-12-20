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

## Amendment (2026-12-20): legacy endpoints are deprecated and off by default

The client survey of watch faces and complications (issue #67, [docs/api/clients/](../api/clients/README.md))
found current users of `/pebble`, which this ADR named as an example of an endpoint to drop. Maintainer decision
on PR #92: **security comes first; full compatibility never justifies a security hole.**

- **An integration that doesn't follow good practice is dropped**, even if a current client uses it. t1scout does
  not add an insecure path (for example an anonymous read on a site without public read) just to serve a client.
- **Every old endpoint is deprecated from day one and off by default.** This covers the whole legacy surface: API
  v1, API v2, `api-secret` header authentication, and endpoints kept for older clients such as `/pebble`. Each
  sits behind a feature flag. A fresh install serves only API v3. This replaces the opt-out setting in the
  Decision above.
- **One exception, to keep migration easy:** `/api/v2/authorization/request`, the v2 path where v3 clients
  obtain their JWT, is a legacy endpoint like the others but **on by default**, so v3 clients keep working on a
  fresh install. t1scout also serves the same exchange at its own v3 path.
- **The migration screen walks the user through the flags.** It asks which clients they use, suggests the flags
  those clients need, and says plainly that these endpoints are deprecated, will be dropped in a future release
  and will not be maintained. The settings UI shows the same for each flag: which clients need it, what it
  exposes, and the endpoint to use instead.
- **`GET /pebble`** is such a legacy endpoint: GlucoDataHandler (Wear OS complications) and the Glance Fitbit face
  read it, cgm-pebble only reads it, urchin uses it optionally. When enabled, t1scout implements the fields these
  clients read (see the survey's recommendation), not the raw-BG and bolus-wizard extras, and still requires a
  credential unless the site has public read.
- **`GET /api/v2/properties`** is a legacy endpoint too, with a subset of keys. Nightguard, Glance and nsfitbit read
  it, all as optional data with every key checked, so missing keys (or a disabled flag) only hide a field.

The rule "old endpoints with no known current users are dropped" is unchanged; `/pebble` no longer serves as its
example. The feature flags and their settings UI are tracked in their own issue.
