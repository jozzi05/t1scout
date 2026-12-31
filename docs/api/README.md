# API compatibility specification

This folder holds the analysis of the Nightscout API that t1scout must reproduce.
It is the benchmark for "drop-in replacement".

The t1scout-native HTTP API is described by the generated OpenAPI document
[`openapi.json`](openapi.json). How it is produced and kept in sync is in
[docs/process/openapi.md](../process/openapi.md).

Legacy Nightscout endpoints are off unless a [legacy flag](legacy-flags.md) is on.

## Pinned reference

| | |
|---|---|
| Project | `nightscout/cgm-remote-monitor` |
| Release | **v15.0.9** (latest stable tag; `package.json` version `15.0.9`) |
| Commit | `c6a0d8ed65637bc90d3090e6e7a0f752041c57fd` (`c6a0d8e`) |
| Pinned on | 2026-12-12 |

Every behaviour in the specs cites `path:line` in that commit, for example
`lib/api/entries/index.js:471-473`. Resource files abbreviate their own router and storage module
(e.g. `api/entries:471` = `lib/api/entries/index.js:471`); each file states its abbreviations at the top.
When the pin moves, every citation must be re-checked.

## API v1

| File | Covers |
|---|---|
| [v1/query.md](v1/query.md) | Shared conventions: mounting, format suffixes, `count`, `find[...]` operators and type coercion, default date window, `_id` forms, sorting, soft-delete, write payload limits, common errors |
| [v1/entries.md](v1/entries.md) | `/api/v1/entries` (+ `current`, by id, by type, `preview`), `/count`, `/times`, `/slice`, `/echo` |
| [v1/treatments.md](v1/treatments.md) | `/api/v1/treatments` |
| [v1/devicestatus.md](v1/devicestatus.md) | `/api/v1/devicestatus` |
| [v1/profile.md](v1/profile.md) | `/api/v1/profile`, `/profile/current`, `/profiles` |
| [v1/food.md](v1/food.md) | `/api/v1/food`, `/food/quickpicks`, `/food/regular` |
| [v1/activity.md](v1/activity.md) | `/api/v1/activity` |
| [v1/status.md](v1/status.md) | `/api/v1/status` (`.json` `.txt` `.html` `.js` `.svg` `.png`) and the settings it exposes |

Not covered here: `/notifications`, `/adminnotifies`, `/alexa`, `/googlehome` (scope decided by the client
survey), and authentication itself, which is specified in [auth.md](auth.md) (issue #51). The credential checks
`/api/v1/verifyauth` and `/api/v1/experiments/test` are specified there too (auth-v1-010…013, auth-v1-020). Each endpoint lists only the permission string it checks.

### Compatibility case IDs

Each documented behaviour has an ID `v1-<area>-<NNN>` (`v1-query-031`, `v1-entries-052`, …). The compatibility
harness turns each ID into a case run against the pinned Nightscout and against t1scout. IDs are stable: never
renumber; retire an ID by marking it removed. Numbers have gaps so related behaviours can be added in place.

Open questions are listed per file as `U-<area>-<n>` under **Unknowns**. They are not guessed; each must be
settled by a case against the pinned container before t1scout relies on it.

### Behaviours most likely to surprise an implementer

- `GET /api/v1/entries` without a suffix or `Accept` answers **tab-separated text**, and `/api/v1/status`
  answers **HTML**; clients use `.json` ([v1-entries-020](v1/entries.md#formats), [v1-status-001](v1/status.md#formats)).
- Every list, count **and delete** without a date or `_id` constraint is limited to the last **4 days**
  ([v1-query-060](v1/query.md#default-date-window-and-date-handling)).
- `find[date]` on entries is numeric: an ISO date there is read as its year ([v1-entries-006](v1/entries.md#get-entries-entriestype)).
- Treatments always return `carbs` and `insulin`, as `null` when absent ([v1-treatments-007](v1/treatments.md#get-treatments)).
- Dedup differs per collection: entries merge on `sysTime`+`type`, treatments replace on
  `identifier` > `_id` > `created_at`+`eventType`(+client ids/amounts), devicestatus skips re-sent `_id`s,
  profile plain-inserts (duplicate `_id` → 500), food upserts by `_id`.
- `count` does not limit DELETE; `count=0` has two legacy meanings ([v1-query-035](v1/query.md#count)).

## Still to come (milestone M1, see the [roadmap](../roadmap.md))

- **Client survey:** which endpoints, parameters, headers and realtime events each real client uses
  (xDrip+, AAPS, Loop, Trio, Juggluco, Nightguard, and others). This decides the v1/v2 surface we support.
- **Auth:** `api-secret` (SHA1), access tokens, roles and permissions, JWT for v3 ([auth.md](auth.md)).
- **API v3** and **realtime** (socket.io events and payloads).
- **Compatibility cases:** the harness is in [compat/](../../compat/README.md) (`mise run test:compat`); cases exist so far
  for part of `/api/v1/entries` and, for realtime, the first `/storage` case (rt-storage-010); they run in CI (job `compat`)
  against Nightscout and t1scout. Still to come: the remaining IDs.
