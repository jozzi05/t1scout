# API v1: devicestatus

Uploader, pump and closed-loop status snapshots (`uploader`, `pump`, `openaps`, `loop`, `xdripjs`, `override`, …).
Shared rules are in [query.md](query.md).

Citations: `path:line` at Nightscout **v15.0.9** (`c6a0d8e`). Router: `lib/api/devicestatus/index.js`
(below: `api/devicestatus`). Storage: `lib/server/devicestatus.js` (below: `server/devicestatus`).

## Endpoints

| Method | Path | Permission | Source |
|---|---|---|---|
| GET | `/api/v1/devicestatus` (`.json`; other suffixes also answer JSON) | `api:devicestatus:read` | `api/devicestatus:81-138` |
| POST | `/api/v1/devicestatus` | `api:devicestatus:read` + `api:devicestatus:create` | `api/devicestatus:152-180` |
| DELETE | `/api/v1/devicestatus` | `api:devicestatus:read` + `api:devicestatus:delete` | `api/devicestatus:245` |
| DELETE | `/api/v1/devicestatus/{id}` or `/*` | `api:devicestatus:read` + `api:devicestatus:delete` | `api/devicestatus:224-243` |

No PUT. Auth details: [auth.md](../auth.md).

## GET `/devicestatus`

| ID | Behaviour | Source |
|---|---|---|
| v1-devicestatus-001 | Default `count` 10. | `api/devicestatus:86-98` |
| v1-devicestatus-002 | In-memory shortcut when `count` is the only query key and the cache (last 24 h, or 48 h with `DEVICESTATUS_DAYS=2`) holds at least `count` records: the newest `count` by `mills` are returned. | `api/devicestatus:100-121`, `lib/server/cache.js:29` |
| v1-devicestatus-003 | Database path: default order `created_at` descending; default window `created_at >= <ISO now − 4 days>`. | `server/devicestatus:197-218,260-263` |
| v1-devicestatus-004 | Typed fields for `find`: e.g. `uploader.battery` (integer), `pump.reservoir` (number), `openaps.iob.iob` (number), `pump.battery.percent` (integer), `isCharging` (boolean); `device` and `created_at` are strings. Full list: `query-coercion.json`. | `lib/server/query-coercion.json` (`devicestatus`) |
| v1-devicestatus-005 | `deNormalizeDates` on: `created_at` re-expressed in `utcOffset`, `utcOffset` removed. | `api/devicestatus:55-74` |
| v1-devicestatus-006 | Refused operator → 400 ([v1-query-042](query.md#find-filters)). Any other failure (including an unparsable date operand) → **500 with body `[]`**. | `api/devicestatus:129-134` |
| v1-devicestatus-007 | No `Last-Modified`/304 support. | `api/devicestatus:81-138` |

## POST `/devicestatus`

| ID | Behaviour | Source |
|---|---|---|
| v1-devicestatus-020 | Body: one object or an array (≤ 10 000); shape errors → 400 ([v1-query-101](query.md#write-payloads)). | `api/devicestatus:153-162` |
| v1-devicestatus-021 | `_id`, if present and not null, must be 24-hex (any case), else **400** `{"status":400,"message":"Invalid _id format","description":"Must be 24-character hex string or omit for auto-generation. Got: <value>"}`. Unlike treatments/entries, UUIDs are refused. | `api/devicestatus:164-169`, `lib/api/shared/objectid-validation.js:5-28` |
| v1-devicestatus-022 | `created_at` is normalised to UTC ISO with milliseconds; missing/unparsable → now. `utcOffset` (minutes) is set from the sent offset. | `server/devicestatus:109-114` |
| v1-devicestatus-023 | `openaps.suggested.predBGs` and `openaps.enacted.predBGs` arrays (`IOB COB UAM ZT`) are truncated to `PREDICTIONS_MAX_SIZE` items (default 288; 0 disables). | `server/devicestatus:12-38,113`, `lib/server/env.js:164-173` |
| v1-devicestatus-024 | No content dedup: every status without `_id` is inserted. | `server/devicestatus:116-156` |
| v1-devicestatus-025 | A 24-hex `_id` already stored (either form) is **not written again**; the response reports the stored id. The same new `_id` twice in one batch stores the first only. Other items of the batch are stored. | `server/devicestatus:45-90,130-148` |
| v1-devicestatus-026 | Response **200**: JSON array of all submitted statuses (including skipped duplicates) with `_id`, normalised `created_at`, `utcOffset`, and for inserted ones `srvModified`/`srvCreated`. | `server/devicestatus:150-170` |
| v1-devicestatus-027 | Database error → **500** `{"status":500,"message":"Mongo Error","description":…}`. | `api/devicestatus:171-174` |

## DELETE

| ID | Behaviour | Source |
|---|---|---|
| v1-devicestatus-040 | `DELETE /devicestatus/{id}`: `id` must be 24-hex or `*`, otherwise **400** `Invalid _id format` (`Must be 24-character hex string. Got: <id>`). | `api/devicestatus:224-229` |
| v1-devicestatus-041 | `/*` or `DELETE /devicestatus?find[...]` deletes everything matching within the default 4-day window (unless `find` constrains dates). `count` does not limit it. | `api/devicestatus:189-245`, `server/devicestatus:220-236` |
| v1-devicestatus-042 | Response `200 {"acknowledged":true,"deletedCount":N,"n":N}`. | `api/devicestatus:216` |

## Examples (generated data)

```http
POST /api/v1/devicestatus HTTP/1.1
Content-Type: application/json

{"device":"synthetic-uploader","created_at":"2026-01-15T08:00:00Z","uploader":{"battery":87},"pump":{"reservoir":112.5}}
```

```json
[{"device":"synthetic-uploader","created_at":"2026-01-15T08:00:00.000Z","uploader":{"battery":87},
  "pump":{"reservoir":112.5},"utcOffset":0,"srvModified":1768464001000,"srvCreated":1768464001000,
  "_id":"65a4f0000000000000000004"}]
```

```http
GET /api/v1/devicestatus.json?count=1&find[created_at][$gte]=2026-01-15T00:00:00Z
```

Returns the same document as a one-element array.

## Storage notes

A resent 24-hex `_id` is skipped, including when the stored row is soft-deleted. That matches Nightscout’s raw
find (`lib/server/devicestatus.js:63`), which does not go through `softDeleted.visible`. Hex-case `_id`s are one
id (ADR 0006 §2 / §8).

Storage known differences: a typed device leaf that does not cast is stored empty and kept in the original
document (KD-39); the Nightscout row keeps the full original document (KD-42); `$exists` on a subtree matches a
JSON object only (KD-43); a v1 write is all or nothing for remaining conversion failures (KD-44); `original` over
512 KiB or 256 keys in one object answers 400 (KD-45). String leaves of `original` are sanitised at write, with one
markup budget per request (`post_sanitises_markup_in_original`, `post_markup_budget_is_per_request`). As Nightscout
(022), `utcOffset` comes from the zone of `created_at` and is 0 when there is none; a sent `utcOffset` is ignored and
never answers 400 (`sent_utc_offset_is_ignored_for_created_at_zone`, `bad_sent_utc_offset_is_not_a_400`). Query
differences are KD-93. The route issue fills the HTTP wording.

## Unknowns

- U-devicestatus-1: The in-memory answer comes from the cache, which stores documents after
  `processRawDataForRuntime` (adds `mills`); whether returned items include `mills` was not traced end to end.
- U-devicestatus-2: Order of the database answer when `sort` is given with a string direction (see U-query-1).
