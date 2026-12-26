# API v1: activity

Heart-rate, step and motion records used by Nightscout Reporter (read) and xDrip+ engineering mode (write).
Shared rules are in [query.md](query.md). Activity carries no glucose: `bpm`, `heartrate` and `steps` are
never mg/dL or mmol/L.

Citations: `path:line` at Nightscout **v15.0.9** (`c6a0d8e`). Router: `lib/api/activity/index.js`
(below: `api/activity`). Storage: `lib/server/activity.js` (below: `server/activity`).

Recorded answers are in `compat/recorded/nightscout-15.0.9/v1-activity-*.json`. A table row states the
status, body shape and compared headers from that recording. Source citations explain the pinned code;
they are not a substitute for the recording.

## Endpoints

| Method | Path | Permission | Source |
|---|---|---|---|
| GET | `/api/v1/activity` (`.json`; other suffixes also answer JSON) | `api:activity:read` | `api/activity:25-28,70` |
| POST | `/api/v1/activity` | `api:activity:read` + `api:activity:create` | `api/activity:106` |
| PUT | `/api/v1/activity` | `api:activity:read` + `api:activity:update` | `api/activity:120` |
| DELETE | `/api/v1/activity/{id}` | `api:activity:read` + `api:activity:delete` | `api/activity:108` |

Write routes exist only when the API secret is set **and** the `careportal` feature is enabled
(`api/activity:146-148`). There is no `DELETE /activity?find=…` and no `DELETE /activity/*`.
Auth details: [auth.md](../auth.md). Body limit 50 MB (`api/activity:17-19`).

## Stored document

Fields the pinned server writes, plus the keys surveyed clients and the generated dataset send.
Everything else is stored as sent. The server does **not** stamp `srvModified` / `srvCreated`
(`lib/server/srv-dates.js:3-5` omits activity; [mig-doc-015](../../migration/documents.md)).

| Field | Type | Notes |
|---|---|---|
| `_id` | ObjectId, serialised as 24-hex string | Server-assigned unless the client sent 24-hex. |
| `created_at` | string | Stored as sent. Missing on POST/PUT → `now.toISOString()` (`server/activity:37-39,96-98`). |
| `type` | string | Client-sent. xDrip+: `hr-bpm`, `steps-total`, `motion-class`. Dataset: `heartrate`, `steps`, `motion`. |
| `bpm` | number | Heart rate, beats per minute (xDrip+ `hr-bpm`). |
| `steps` | number | Step count. |
| `accuracy` | number | xDrip+ sensor accuracy. |
| `heartrate` | number | Dataset heart-rate number. |
| `enteredBy` | string | Client-sent author. |
| `timeStamp` | number | xDrip+ epoch ms. |
| `class` | string | xDrip+ motion class. |
| `identifier` | string | Dataset client id. |
| `isValid` | boolean | `false` marks a deleted row. Default v1 GET includes a row with `isValid: false` (v1-activity-005). |

## GET `/activity`

The activity router sets no default `count` (`api/activity:28-72`). With no `count`, `parseCount` returns
null and the cursor has no limit (`lib/server/count.js:123-128`). A setup document that omits `created_at`
is the only way a recorded default-window case can keep a stable in-window row: Nightscout stamps `now`,
and the window is `created_at >= now − 4 days` on the recording day.

| ID | Behaviour | Source |
|---|---|---|
| v1-activity-001 | Reporter query: `find[created_at]` bounds and `count=100000`. Recorded **200**, JSON array of both matching rows, newest `created_at` first. Headers: `content-type: application/json; charset=utf-8`, `last-modified: Thu, 15 Jan 2026 09:00:00 GMT`. Settles [U-reporter-1](../clients/nightscout-reporter.md). | `api/activity:28-72`; Reporter R9 |
| v1-activity-002 | `count=1` on the same window: recorded **200**, JSON array of the newest matching row only. | `server/activity:125-128`, `lib/server/count.js:123-128` |
| v1-activity-003 | Absent `count` on the same two-row window: recorded **200**, JSON array of both matching rows, newest first. Source is unlimited within the window (no router default). | `api/activity:28`, `lib/server/count.js:22-34,123-128` |
| v1-activity-004 | Default `GET /api/v1/activity.json` with no `find`: recorded **200**, JSON array of only the row Nightscout stamped now. The setup row with `created_at` `2020-01-01T00:00:00.000Z` is absent. Compared `created_at` is ignored. | `server/activity:160-163`, `lib/server/query.js:121-139,308-310` |
| v1-activity-005 | Default GET of a setup row with `isValid: false` and no `created_at`: recorded **200**, JSON array containing that row, including `isValid: false`. The old `created_at` row is absent. Compared `created_at` is ignored. | `server/activity:115-136` |
| v1-activity-006 | `find[isValid]=false` plus a two-sided `created_at` window, against a stored row with boolean `isValid: false`: recorded **200** `[]`. | `lib/server/query.js:52-64,290-321`, `lib/server/query-coercion.json` (`"activity": {}`) |
| v1-activity-007 | Default order `created_at` descending. Two rows with the same `created_at`: recorded **200**, order `_id` `65a4f00000000000000000c2` then `65a4f00000000000000000c1`. That equal-`created_at` order is **observed, not relied on**. | `server/activity:121-122` |
| v1-activity-008 | `find[type]=hr-bpm` plus the window: recorded **200**, JSON array of only the `hr-bpm` row. The activity schema declares no types (`lib/server/query-coercion.json` `"activity": {}`). | `lib/server/query.js:52-64`, `lib/server/query-coercion.json` |
| v1-activity-009 | `find[_id]=<24-hex>` lower-case and upper-case: recorded **200**, JSON array of the matching stored row. `find[_id]=<UUID>`: recorded **200** `[]`. Activity `queryOpts` has no `uuidHandling`. | `server/activity:108-113,160-163`, `lib/server/query.js:146-207` |
| v1-activity-010 | Empty collection with a `created_at` window: recorded **200** `[]`. | `api/activity:70` |
| v1-activity-011 | `GET /api/v1/activity` with no suffix: recorded **200**, `content-type: application/json; charset=utf-8`, JSON array of the matching row. | `api/activity:70` |
| v1-activity-012 | GET with `If-Modified-Since: Thu, 15 Jan 2026 08:00:00 GMT` after a setup row whose `created_at` is that instant: recorded **304**, empty body, `content-type` null, `last-modified: Thu, 15 Jan 2026 08:00:00 GMT`. v1-activity-001 recorded `Last-Modified` equal to the newest returned `created_at`. | `api/activity:29,40-68` |
| v1-activity-013 | `find[created_at][$gte]=not-a-date`: recorded **500**, `content-type: application/json; charset=utf-8`, body `{"status":500,"message":"Internal Server Error"}`. | `api/activity:34-38`, `lib/server/query.js:103-108` |
| v1-activity-014 | `find[$where]=1`: recorded **400**, body `{"status":400,"message":"Server-side JavaScript is not allowed in database queries"}` ([v1-query-043](query.md#find-filters)). | `api/activity:35`, `lib/api/shared/query-error.js:25-32` |
| v1-activity-015 | `find[bpm]=70` against a stored numeric `bpm` 70, plus the window: recorded **200** `[]`. `legacyNumericDefaults('activity')` still reads `date` and `sgv` as numbers. | `lib/server/query.js:52-64`, `lib/server/query-coercion.json` |
| v1-activity-016 | `count=0` with a two-sided `created_at` window: recorded **200**, JSON array of both matching rows. Headers: `deprecation: true`, `warning: 299 - "count=0 is deprecated (API_V1_COUNT_ZERO_WINDOW) and may be refused by a future major release; send a whole number of documents, 1 or greater"`. | `lib/api/index.js:106-113`, `lib/server/count.js:123-128` |

`If-Modified-Since` on an **empty** result runs `d1.getTime()` with `d1 == null` (`api/activity:40,62`).
That throws inside the callback, so the pinned Nightscout process can die. Spec note only; no case
(a case would take the recording container down). t1scout must answer 200 `[]` there once the route
exists.

`legacyNumericDefaults` does not type `bpm`, `steps` or `created_at`. Other fields stay strings except
`created_at` date normalisation ([v1-query-062](query.md#default-date-window-and-date-handling)).

## POST `/activity`

| ID | Behaviour | Source |
|---|---|---|
| v1-activity-020 | POST of an xDrip+ `hr-bpm` array (`type`, `timeStamp`, `created_at`, `bpm`, `accuracy`): recorded **200**, JSON array of the submitted document with `_id` added. No `srvModified`. Answer is the submitted documents, changed in place, not a read-back. | `api/activity:76-102`, `server/activity:21-75` |
| v1-activity-021 | POST of xDrip+ `steps-total` and `motion-class`: recorded **200**, JSON array keeping `steps` and `class`, each with `_id` added. | `server/activity:36-54` |
| v1-activity-022 | POST of dataset `heartrate` / `steps` / `motion`: recorded **200**, JSON array keeping `heartrate`, `identifier` and `enteredBy`, each with `_id` added. | `server/activity:36-54` |
| v1-activity-023 | POST missing `created_at`: recorded **200**, JSON array with `created_at` present (compared value ignored) and `_id` added. | `server/activity:37-39` |
| v1-activity-024 | POST `created_at` `2026-01-15T10:00:00+02:00`: recorded **200**, JSON array whose `created_at` is that same spelling. GET spelling of a stored `+02:00` value is U-activity-10. t1scout GET will emit canonical UTC ISO of the stored Instant (KD-77). | `server/activity:37-39` |
| v1-activity-025 | Setup POSTs one array with the same `_id` twice, then GET `find[_id]`: recorded **200**, one row, `bpm` 71, no `extraKey`. | `server/activity:47-62` |
| v1-activity-026 | POST of two documents with the same `_id`: recorded **200**, JSON array echoing **both** submitted documents. | `api/activity:101`, `server/activity:35-75` |
| v1-activity-027 | POST with a UUID `_id`: recorded **400**, body `{"status":400,"message":"Invalid _id format","description":"Must be 24-character hex string or omit for auto-generation. Got: 00000000-0000-4000-8000-00000000a001"}`. | `api/activity:88-93`, `lib/api/shared/objectid-validation.js:6-12` |
| v1-activity-028 | POST body `[]`: recorded **200** `[]`. | `lib/api/shared/write-payload.js:25-32`, `server/activity:22-24` |
| v1-activity-029 | POST with unknown key `unknownField`: recorded **200**, JSON array keeping that key, with `_id` added. | `server/activity:36-54` |
| v1-activity-030 | POST `bpm: "n/a"`: recorded **200**, JSON array keeping `bpm` as `"n/a"`. t1scout typed columns reject that value (KD-70). | `lib/server/query-coercion.json` (`activity`) |

## PUT `/activity`

| ID | Behaviour | Source |
|---|---|---|
| v1-activity-040 | PUT replace by `_id`: recorded **200**, JSON object of the submitted fields (`bpm` 71). Replace effect is covered by v1-activity-025. | `api/activity:120-141`, `server/activity:86-106` |
| v1-activity-041 | PUT without `_id`: recorded **200**, JSON object of the submitted fields plus a server-assigned `_id`. | `server/activity:13-18,95` |

PUT `_id` if present must be 24-hex; `undefined` / `null` are allowed (`lib/api/shared/objectid-validation.js:6-12`).

## DELETE

| ID | Behaviour | Source |
|---|---|---|
| v1-activity-050 | `DELETE /activity/{id}` of a known 24-hex `_id`: recorded **200** `{}`. | `api/activity:108-116` |
| v1-activity-051 | Unknown 24-hex `_id`: recorded **200** `{}`. | `api/activity:114-116` |
| v1-activity-052 | Non-hex `_id`: recorded **400**, body `{"status":400,"message":"Invalid _id format","description":"Must be 24-character hex string. Got: not-a-hex-id"}`. | `api/activity:110-113` |

## Examples (synthetic documents)

```http
POST /api/v1/activity HTTP/1.1
Content-Type: application/json

[{"type":"hr-bpm","timeStamp":1768464000000,"created_at":"2026-01-15T08:00:00.000Z","bpm":70,"accuracy":1}]
```

```http
GET /api/v1/activity.json?find[created_at][$gte]=2026-01-15T00:00:00.000Z&find[created_at][$lte]=2026-01-16T00:00:00.000Z&count=100000
```

Recorded response bodies live in `compat/recorded/nightscout-15.0.9/v1-activity-*.json`.

## t1scout notes

Storage for Nightscout activity documents is in place (`activity` and `ns_activity`). HTTP notes apply once
the v1 activity route is served (#155).

- `created_at` is an Instant. Filters compare Instants, not ISO strings.
- Typed columns (`bpm`, `steps`, `accuracy`, `heartrate`, `created_at`) are coerced. Nightscout leaves
  those operands as strings (v1-activity-015 recorded `[]` for `find[bpm]=70` against numeric 70). Unknown
  `find` fields answer 400.
- KD-70: a modelled field Nightscout would store as sent (for example `bpm: "n/a"`) answers 400.
- KD-77: GET `created_at` is canonical UTC ISO of the stored Instant. Nightscout GET returns `created_at` as
  sent (`+02:00` stays `+02:00`). `created_at_text` is omitted because no client relies on the spelling.
- Default v1 visibility is all rows: v1-activity-005 recorded the default read including `isValid: false`.
- HTTP `count` cap, keyset pages, auth, and `If-Modified-Since` on an empty list belong to the route work.

## Unknowns

- U-activity-10: GET spelling of `created_at` sent as `…+02:00`. v1-activity-024 records the POST answer
  only (the submitted document, changed in place). No GET of that stored document was recorded.
