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
| `v1.entries.read` | GET `/api/v1/entries`, `/api/v1/entries/{spec}` (also with a `.json`, `.csv`, `.tsv`, `.txt` or `.html` suffix) | [xdrip](clients/xdrip.md), [nightguard](clients/nightguard.md), [trio](clients/trio.md), [xdrip4ios](clients/xdrip4ios.md), [glucodatahandler](clients/glucodatahandler.md), [nightscout-reporter](clients/nightscout-reporter.md), [nightscout-librelink-up](clients/nightscout-librelink-up.md), [home-assistant](clients/home-assistant.md), [nsfitbit](clients/nsfitbit.md), [pebble-watchfaces](clients/pebble-watchfaces.md), [nightwear](clients/nightwear.md), [garmin-xdrip-watchface](clients/garmin-xdrip-watchface.md), [zightscout](clients/zightscout.md), [loopfollow](clients/loopfollow.md) | entries | `/api/v3/entries` | off |
| `v1.entries.write` | POST, DELETE `/api/v1/entries` (also with the `.json` suffix) | [xdrip](clients/xdrip.md), [juggluco](clients/juggluco.md), [loop](clients/loop.md), [trio](clients/trio.md), [xdrip4ios](clients/xdrip4ios.md), [glucodatahandler](clients/glucodatahandler.md), [nightscout-reporter](clients/nightscout-reporter.md), [nightscout-librelink-up](clients/nightscout-librelink-up.md) | entries | `/api/v3/entries` | off |
| `v1.profile.read` | GET `/api/v1/profile`, `/api/v1/profile/current`, `/api/v1/profiles` (also with the `.json` suffix) | [loop](clients/loop.md), [trio](clients/trio.md), [nightguard](clients/nightguard.md), [xdrip4ios](clients/xdrip4ios.md), [nsfitbit](clients/nsfitbit.md), [pebble-watchfaces](clients/pebble-watchfaces.md), [loopfollow](clients/loopfollow.md) | profile | `/api/v3/profile` | off |
| `v1.profile.write` | POST, PUT, DELETE `/api/v1/profile`, DELETE `/api/v1/profile/{id}` (also with the `.json` suffix) | [loop](clients/loop.md), [trio](clients/trio.md) | profile | `/api/v3/profile` | off |
| `v1.devicestatus.read` | GET `/api/v1/devicestatus` (with any suffix: `.json`, `.csv`, … all answer JSON) | [xdrip](clients/xdrip.md), [nightguard](clients/nightguard.md), [xdrip4ios](clients/xdrip4ios.md), [nightscout-reporter](clients/nightscout-reporter.md), [pebble-watchfaces](clients/pebble-watchfaces.md), [loopfollow](clients/loopfollow.md) | device status | `/api/v3/devicestatus` | off |
| `v1.devicestatus.write` | DELETE `/api/v1/devicestatus`, DELETE `/api/v1/devicestatus/{id}` | [xdrip](clients/xdrip.md), [loop](clients/loop.md), [trio](clients/trio.md), [xdrip4ios](clients/xdrip4ios.md) | device status | `/api/v3/devicestatus` | off |
| `v1.treatments.read` | GET `/api/v1/treatments` (also with a suffix such as `.json`; every suffix answers JSON) | [xdrip](clients/xdrip.md), [nightguard](clients/nightguard.md), [trio](clients/trio.md), [xdrip4ios](clients/xdrip4ios.md), [nsfitbit](clients/nsfitbit.md), [pebble-watchfaces](clients/pebble-watchfaces.md), [nightscout-reporter](clients/nightscout-reporter.md), [loopfollow](clients/loopfollow.md) | treatments | `/api/v3/treatments` | off |
| `v1.treatments.write` | POST, PUT, DELETE `/api/v1/treatments`; DELETE `/api/v1/treatments/{id}` (also with the `.json` suffix; `/{id}` includes `/*`) | [xdrip](clients/xdrip.md), [juggluco](clients/juggluco.md), [loop](clients/loop.md), [trio](clients/trio.md), [xdrip4ios](clients/xdrip4ios.md), [nightguard](clients/nightguard.md), [zightscout](clients/zightscout.md) | treatments | `/api/v3/treatments` | off |
| `v1.status` | GET `/api/v1/status` (also with a `.json`, `.txt`, `.html`, `.js`, `.png` or `.svg` suffix) | [xdrip](clients/xdrip.md), [nightguard](clients/nightguard.md), [home-assistant](clients/home-assistant.md), [nightscout-reporter](clients/nightscout-reporter.md), [nightwear](clients/nightwear.md), [zightscout](clients/zightscout.md), [gluroo](clients/gluroo.md), [loopfollow](clients/loopfollow.md) | site settings | none yet | off |
| `v1.verifyauth` | GET `/api/v1/verifyauth` | [gluroo](clients/gluroo.md) | credentials | none yet | off |
| `v1.experiments.test` | GET `/api/v1/experiments/test` | [loop](clients/loop.md), [xdrip4ios](clients/xdrip4ios.md), [gluroo](clients/gluroo.md) | credentials | none yet | off |

The credential checks only report on a credential the server can read. Loop and xDrip4iOS send the API
secret, and xDrip4iOS also a raw access token, in the `api-secret` header: with `v1.experiments.test` they also need
group `api-secret` and `api-secret.header`. Gluroo sends `?secret=`: it needs `api-secret.query`. A credential from a
source that is off counts as a bad one (`verifyauth` all false, `experiments/test` 401). See
[auth.md](auth.md#get-apiv1verifyauth).

LoopFollow reads with `?token=` only, so it needs no `api-secret` switch. Its treatment reads
(`GET /api/v1/treatments.json`) need the `v1.treatments.read` flag in the table above.
Its token creation through `/api/v2/authorization/subjects` is not served: users paste a token
instead ([loopfollow.md](clients/loopfollow.md#creating-a-token-from-the-api-secret)).

The `.json` paths in the catalogue are the client-facing contract. A recognised suffix on the last
path segment under `/api/v1` is stripped and turned into `Accept` before routing, so handlers
register the unsuffixed path only. One exception: Nightscout accepts `.js` on status only
(`lib/api/status.js:10-12`; `/api/v1/entries.js` is 404), so `/api/v1/status.js` is bound as its own path.

Nightscout also mounts the v1 app under `/api/v2/…` (`/api/v2/entries`, …). No surveyed client uses
that mount ([auth.md](auth.md), "API v1 (and v1 under `/api/v2`)"). t1scout does not serve it.

## `v2`

| Id | Method and path | Clients | Data | Replacement | Default |
|---|---|---|---|---|---|
| `v2.authorization.request` | GET `/api/v2/authorization/request/{token}` | [aaps](clients/aaps.md), [juggluco](clients/juggluco.md), [nightguard](clients/nightguard.md), [nightscout-librelink-up](clients/nightscout-librelink-up.md) | credentials | the canonical v3 path once its ticket names it | off |
| `v2.properties` | GET `/api/v2/properties` | [nightguard](clients/nightguard.md), [glance](clients/glance.md), [nsfitbit](clients/nsfitbit.md), [loopfollow](clients/loopfollow.md) (`/dbsize`, optional) | entries, treatments, device status | none yet | off |

LoopFollow asks for the key selection `/api/v2/properties/dbsize` and hides its database size display when the key is
missing, so a `v2.properties` without `dbsize` is enough for it.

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

## Operators

Flag changes made outside the server (`sqlite3`, swapping or restoring the database file under a
running server) take effect at the next restart or the next change of that switch. The startup log
lists the served flag ids.

## Known difference from Nightscout

Nightscout serves a registered legacy route whenever the process is up. t1scout answers a disabled
legacy endpoint like an unknown route (404).
