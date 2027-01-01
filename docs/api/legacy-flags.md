# Legacy compatibility flags

Legacy Nightscout APIs (v1, v2, `/pebble`, and the `api-secret` header) sit behind two-level
switches. Each endpoint flag belongs to a group. The flag is **served** only when its group is on
**and** the flag itself is on. Turning a group off hides every flag in that group; turning the group
back on restores the previous endpoint selection.

A fresh install serves only API v3: every group and every flag is **off**. The v2 token exchange
(`v2` and `v2.authorization.request`) stays off until a maintainer decision; the code holds that
choice in one constant.

A disabled legacy endpoint is answered like an unknown route: the same status, headers and body as a
path that was never registered, for every method, including HEAD and OPTIONS. HEAD follows GET. The
answer carries no `Allow` header. That equality holds while no outer router layer bases its response
on which route matched. CORS answers OPTIONS for every path. Body limits and `nosniff` wrap disabled
and unknown paths alike. Later timeouts and rate limits stay independent of the matched path
(rate-limit by client).

Ids below are the stable contract with the database, the admin API and the settings UI. They are
never renamed.

## Groups

| Id | Default |
|---|---|
| `v1` | off |
| `v2` | off |
| `api-secret` | off |
| `watch` | off |

## `v1`

| Id | Method and path | Clients | Data | Replacement | Default |
|---|---|---|---|---|---|
| `v1.entries.read` | GET `/api/v1/entries`, `/api/v1/entries/{spec}` (also with a `.json`, `.csv`, `.tsv`, `.txt` or `.html` suffix) | [xdrip](clients/xdrip.md), [nightguard](clients/nightguard.md), [trio](clients/trio.md), [xdrip4ios](clients/xdrip4ios.md), [glucodatahandler](clients/glucodatahandler.md), [nightscout-reporter](clients/nightscout-reporter.md), [nightscout-librelink-up](clients/nightscout-librelink-up.md), [home-assistant](clients/home-assistant.md), [nsfitbit](clients/nsfitbit.md), [pebble-watchfaces](clients/pebble-watchfaces.md), [nightwear](clients/nightwear.md), [garmin-xdrip-watchface](clients/garmin-xdrip-watchface.md), [zightscout](clients/zightscout.md) | entries | `/api/v3/entries` | off |
| `v1.entries.write` | POST, DELETE `/api/v1/entries` (also with the `.json` suffix) | [xdrip](clients/xdrip.md), [juggluco](clients/juggluco.md), [loop](clients/loop.md), [trio](clients/trio.md), [xdrip4ios](clients/xdrip4ios.md), [glucodatahandler](clients/glucodatahandler.md), [nightscout-reporter](clients/nightscout-reporter.md), [nightscout-librelink-up](clients/nightscout-librelink-up.md) | entries | `/api/v3/entries` | off |
| `v1.profile.read` | GET `/api/v1/profile`, `/api/v1/profile/current` (also with the `.json` suffix) | [loop](clients/loop.md), [trio](clients/trio.md), [nightguard](clients/nightguard.md), [xdrip4ios](clients/xdrip4ios.md), [nsfitbit](clients/nsfitbit.md), [pebble-watchfaces](clients/pebble-watchfaces.md) | profile | `/api/v3/profile` | off |
| `v1.profile.write` | POST, PUT `/api/v1/profile` (also with the `.json` suffix) | [loop](clients/loop.md), [trio](clients/trio.md) | profile | `/api/v3/profile` | off |
| `v1.verifyauth` | GET `/api/v1/verifyauth` | [gluroo](clients/gluroo.md) | credentials | none yet | off |
| `v1.experiments.test` | GET `/api/v1/experiments/test` | [loop](clients/loop.md), [xdrip4ios](clients/xdrip4ios.md), [gluroo](clients/gluroo.md) | credentials | none yet | off |

The credential checks only report on a credential the server can read. Loop and xDrip4iOS send the API
secret, and xDrip4iOS also a raw access token, in the `api-secret` header: with `v1.experiments.test` they also need
group `api-secret` and `api-secret.header`. Gluroo sends `?secret=`: it needs `api-secret.query`. A credential from a
source that is off counts as a bad one (`verifyauth` all false, `experiments/test` 401). See
[auth.md](auth.md#get-apiv1verifyauth).

The `.json` paths in the catalogue are the client-facing contract. A recognised suffix on the last
path segment under `/api/v1` is stripped and turned into `Accept` before routing, so handlers
register the unsuffixed path only.

Nightscout also mounts the v1 app under `/api/v2/…` (`/api/v2/entries`, …). No surveyed client uses
that mount ([auth.md](auth.md), "API v1 (and v1 under `/api/v2`)"). t1scout does not serve it.

## `v2`

| Id | Method and path | Clients | Data | Replacement | Default |
|---|---|---|---|---|---|
| `v2.authorization.request` | GET `/api/v2/authorization/request/{token}` | [aaps](clients/aaps.md), [juggluco](clients/juggluco.md), [nightguard](clients/nightguard.md), [nightscout-librelink-up](clients/nightscout-librelink-up.md) | credentials | the canonical v3 path once its ticket names it | off |
| `v2.properties` | GET `/api/v2/properties` | [nightguard](clients/nightguard.md), [glance](clients/glance.md), [nsfitbit](clients/nsfitbit.md) | entries, treatments, device status | none yet | off |

## `api-secret`

| Id | Method and path | Clients | Data | Replacement | Default |
|---|---|---|---|---|---|
| `api-secret.header` | none (credential source: the `api-secret` header) | [xdrip](clients/xdrip.md), [loop](clients/loop.md), [trio](clients/trio.md), [juggluco](clients/juggluco.md), [xdrip4ios](clients/xdrip4ios.md), [glucodatahandler](clients/glucodatahandler.md), [nightscout-librelink-up](clients/nightscout-librelink-up.md), [home-assistant](clients/home-assistant.md), [nightwear](clients/nightwear.md), [nsfitbit](clients/nsfitbit.md), [zightscout](clients/zightscout.md) | credentials | use a device token | off |
| `api-secret.query` | none (credential source: query `?secret=`) | [gluroo](clients/gluroo.md) | credentials | use a device token | off |

A value from a disabled credential source (`api-secret` header or `?secret=`) counts as a failed
credential: the request is refused and public read does not apply. Body `secret` is decided with
the body-source follow-up. See [auth.md](auth.md#compatibility-vs-our-defaults).

## `watch`

| Id | Method and path | Clients | Data | Replacement | Default |
|---|---|---|---|---|---|
| `watch.pebble` | GET `/pebble` | [glucodatahandler](clients/glucodatahandler.md), [glance](clients/glance.md), [pebble-watchfaces](clients/pebble-watchfaces.md) | entries, treatments, device status | none yet | off |

## Stored state

Changed switches live in `ns_legacy_flags`. A missing row means the release default from the
catalogue. Ids the running release does not know are ignored and logged, never served.

Each later endpoint ticket adds its flag to the catalogue, a row here, and its tests. Handlers bind
only through the catalogue route constants, inside `legacy_routes` in `crates/t1scout`. A new legacy
path is added to the known-legacy-path list used by the all-flags-off probe and to the catalogue in
the same PR.

## Setting switches at startup

Until the settings screen exists, operators turn legacy endpoints on with the `T1SCOUT_LEGACY_FLAGS`
environment variable (or `--legacy-flags`): a comma-separated list of **endpoint flag ids** from the
tables above. For xDrip+ uploading and reading glucose:

```sh
T1SCOUT_LEGACY_FLAGS=v1.entries.read,v1.entries.write,api-secret.header
```

- **Endpoint ids only; the group follows.** Listing an endpoint id turns on that flag and its group.
  Group ids (`v1`, `v2`, `api-secret`, `watch`) are refused: a group alone serves nothing.
- **Applied at every start.** The server compares the list with the stored switches and changes only
  those that differ. Each change is stored in `ns_legacy_flags` and recorded in the audit log as
  actor `system` with no client IP. A restart with the same list writes nothing.
- **The list is the whole list.** While the variable is set, listed flags (and their groups) are on
  and every other switch goes back to its default. Removing an id turns that flag off at the next
  start; removing a group's last flag turns the group off, and its other flags go back to their
  defaults too (unlike the group switch in the settings screen, which keeps them). Changes that
  close access are applied before changes that open it.
- **Only on, beyond the defaults.** The list can turn switches on; everything unlisted goes back to
  its catalogue default. A switch that is on by default cannot be turned off from the variable.
  "Back to the default" is stored as a row holding the current default value, so if a later release
  changes that default, the row keeps the old value once the variable is unset.
- **Unset keeps the stored state.** Starting without the variable changes nothing.
- **Empty resets.** `T1SCOUT_LEGACY_FLAGS=` (set but empty) turns every switch back to its default:
  the way to turn all legacy access off from the environment. Empty items are skipped, so a trailing
  comma is fine.
- **An unknown or group id stops startup** (exit code 2, before the database is opened). The error
  names the variable, the bad value and the valid ids. Spaces are not trimmed:
  `v1.entries.read, v1.entries.write` is refused because of `" v1.entries.write"`.
- **A failed write stops startup** before the server listens. Changes already made stay stored and
  audited; the next start applies the rest.
- **`api-secret.query` puts the secret in URLs.** Clients send the hash of the API secret as
  `?secret=`, so it ends up in reverse-proxy and access logs. List it only for a client that needs it
  (Gluroo); prefer `api-secret.header`.

The startup log has one line with the ids served once the variable is applied.

## Operators

Turn switches on and off with `T1SCOUT_LEGACY_FLAGS` ([above](#setting-switches-at-startup)). Flag
changes made outside the server (`sqlite3`, swapping or restoring the database file under a running
server) take effect at the next restart or the next change of that switch. While
`T1SCOUT_LEGACY_FLAGS` is set, such changes are **reverted** at the next restart (and audited as
`system`), because the variable wins. For switches that are on by default, see "Only on, beyond the
defaults" under [Setting switches at startup](#setting-switches-at-startup). The startup log lists
the served flag ids.

## Known difference from Nightscout

Nightscout serves a registered legacy route whenever the process is up. t1scout answers a disabled
legacy endpoint like an unknown route (404).
