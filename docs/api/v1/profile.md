# API v1: profile

Therapy profiles (basal, carb ratio, sensitivity, targets). Each document is a profile **set**: `defaultProfile`,
`store` (named profiles), `startDate`, `units`, … Shared rules are in [query.md](query.md).

Citations: `path:line` at Nightscout **v15.0.9** (`c6a0d8e`). Router: `lib/api/profile/index.js`
(below: `api/profile`). Storage: `lib/server/profile.js` (below: `server/profile`).

## Endpoints

| Method | Path | Permission | Source |
|---|---|---|---|
| GET | `/api/v1/profile` (`.json`) | `api:profile:read` | `api/profile:58-63` |
| GET | `/api/v1/profile/current` | `api:profile:read` | `api/profile:66-77` |
| GET | `/api/v1/profiles` (with `find`) | `api:profile:read` | `api/profile:31-55` |
| POST | `/api/v1/profile` | `api:profile:read` + `api:profile:create` | `api/profile:93-123` |
| PUT | `/api/v1/profile` | `api:profile:read` + `api:profile:update` | `api/profile:126-148` |
| DELETE | `/api/v1/profile` (prune) | `api:profile:read` + `api:profile:delete` | `api/profile:150-167` |
| DELETE | `/api/v1/profile/{id}` | `api:profile:read` + `api:profile:delete` | `api/profile:169-179` |

Auth details: [auth.md](../auth.md). All responses are JSON regardless of suffix.

## Reads

| ID | Behaviour | Source |
|---|---|---|
| v1-profile-001 | `GET /profile` returns profile documents newest first by `startDate` desc, then `_id` desc; **no `find`**, no date window. Default `count` 10. | `api/profile:58-63`, `server/profile:13,134-147` |
| v1-profile-002 | `GET /profile` ignores read errors: the body is `null` with status 200. | `api/profile:60-62`, `lib/storage/run-with-callback.js` (callback `(err, null)`) |
| v1-profile-003 | `GET /profile/current` returns **one object** (not an array): the first by `startDate` desc, `_id` desc; `null` if none. Read error → 500 `Internal Server Error`. Storage (#129) implements this order as core `profile::newest_ids` plus a Nightscout tie rank on `ns_profile` (`id_kind ASC`, `ns_id DESC`); core `current` stays `valid_from DESC`, core `id DESC`. | `api/profile:66-77`, `server/profile:196-200` |
| v1-profile-004 | `GET /profiles` supports `find`; default `count` 10; sort `startDate` desc, `_id` desc, or `sort[f]=1` (asc) / anything else (desc). | `api/profile:31-55`, `server/profile:149-193` |
| v1-profile-005 | `GET /profiles` without a `startDate`/`dateString`/`_id` constraint only returns profiles with `startDate >= <ISO now − 4 days>` (string comparison), so a plain `/profiles` usually returns `[]` for long-lived profiles. | `server/profile:153-157`, `lib/server/query.js:121-139` |
| v1-profile-006 | `GET /profiles` errors: refused operator → 400; anything else → 500 `{"status":500,"message":"Unable to read profiles"}`. | `api/profile:45-49` |
| v1-profile-007 | `find` values are not given the legacy numeric `date`/`sgv` reading; typed fields: `isValid` and `loopSettings.*` booleans/numbers, `utcOffset`, `srvCreated`, `srvModified`. | `server/profile:151-157`, `lib/server/query-coercion.json` (`profile`) |
| v1-profile-008 | Soft-deleted profiles (`isValid:false`) are hidden from all three reads. Storage (#129) skips them in Nightscout `current`. | `server/profile:145,176,198` |

## POST `/profile`

| ID | Behaviour | Source |
|---|---|---|
| v1-profile-020 | Body: one object or an array (NightscoutKit sends arrays). No size check. | `api/profile:94-99` |
| v1-profile-021 | `_id` (if present, not null) must be 24-hex, else **400** `Invalid _id format` (`Must be 24-character hex string or omit for auto-generation. Got: <value>`). | `api/profile:101-106` |
| v1-profile-022 | Missing `created_at` → now (UTC ISO). `startDate` must be a string, finite number, date or null, else **500** `Mongo Error`. `startDate` is stored as sent (not normalised). | `server/profile:52-65,259-268` |
| v1-profile-023 | **Plain insert, no dedup**: re-posting a document with an `_id` that exists fails the request with **500** `Mongo Error` (duplicate key); without `_id` every POST adds a new profile document. Storage (#129) rejects a duplicate `_id` (including a soft-deleted row, and 24-hex of either case) before the clock tick. | `server/profile:67-79` (`insertMany`) |
| v1-profile-024 | Response **200**: JSON array of the inserted documents with `_id`, `created_at`, `srvModified`, `srvCreated`. | `server/profile:73-80`, `api/profile:113-122` |

## t1scout notes on POST, `/profile` and `/profile/current`

POST and PUT `/api/v1/profile` are served behind the `v1.profile.write` flag, GET `/api/v1/profile` and
`/api/v1/profile/current` behind `v1.profile.read` ([legacy-flags.md](../legacy-flags.md)); all also with the `.json`
suffix and a trailing slash. PUT, DELETE and `/profiles` have their own notes below.

- POST needs `api:profile:create` and `api:profile:read`; the reads need `api:profile:read`. The check runs
  before the body is read, so a missing credential answers 401 before any 400 or 413.
- `/profile` answers visible profiles newest `startDate` first (missing `startDate` last), ties in `/profile/current`
  order (ObjectIds before string `_id`s, then `_id` desc), so `/profile?count=1` equals `/profile/current`
  (v1-profile-001, 008). It reads `count` only: `find` and `sort` are ignored, as upstream (Nightguard N16 sends
  both). A bad `count` answers 400 (v1-query-031); `count=0` answers 10 with the deprecation headers
  (v1-query-034/035). At most 1 000 documents (KD-90). JSON without `Vary`, with or without the suffix (Trio T11,
  xDrip4iOS X12). Any read error answers 200 `null` (v1-profile-002).
- POST answers **200** with the stored documents in request order (`application/json; charset=utf-8`, Trio T9), read
  back inside the write transaction: the answer equals what `/profile/current` later returns, with `startDate` and
  `created_at` normalised to UTC ISO and `srvModified` = `srvCreated` = the write stamp (epoch ms). `count` and `sort`
  are ignored (v1-query-033). `[]` stores nothing and writes no audit row.
- A batch is stored all or nothing (KD-51); a profile `units` that is absent or `""` answers 400 on `units` (KD-91).
- A stored `_id` (either hex case, soft-deleted included) answers 500 `Mongo Error` with a fixed `description`
  (v1-profile-023).
- `/profile/current` ignores the query string. A read error answers 500 `{"status":500,"message":"Internal Server
  Error"}`.

Tests: `crates/t1scout/src/v1_profile_tests.rs` (routes, auth, client shapes),
`crates/t1scout-nightscout/src/v1/profile_tests.rs` (answer, clock, batch, error bodies, the `/profile` cap) and
`crates/t1scout-nightscout/src/profile/query_tests.rs` (`/profile` tie order and query plans).

## t1scout notes on `/profiles`

GET `/api/v1/profiles` is served behind `v1.profile.read`, with the `.json` suffix and a trailing slash, and needs
`api:profile:read`.

- `find` goes through the shared parser ([query.md](query.md#t1scout-query-language)): the 4-day window on
  `startDate` unless `startDate` or `_id` is constrained (v1-profile-005, v1-query-060/072), `_id` in either hex case,
  a UUID `_id` matched against `identifier` (v1-query-071), soft-deleted profiles hidden (v1-profile-008).
- Filterable fields are the modelled ones: `_id`, `identifier`, `startDate`, `created_at`, `defaultProfile`, `units`
  (as sent), `srvModified`, `srvCreated`, `app`, `subject`, `modifiedBy`, `isReadOnly`, `readOnly`, `readonly`.
  `startDate` and `created_at` compare as instants, `srvModified` and `srvCreated` as numbers (v1-profile-007).
  `loopSettings.*`, `utcOffset`, `dateString`, `enteredBy`, `store.*` and any other field answer **400** (Nightscout
  filters `loopSettings.*` and `utcOffset` as typed values: a known difference, ADR 0006 decision 4).
- `find[isValid]` filters on whether the profile is live, and naming it turns off the default hiding:
  `find[isValid]=false` lists soft-deleted profiles, `find[isValid]=true` only live ones (v1-query-090,
  v1-profile-008). Tests: `profiles_is_valid_false_lists_soft_deleted`, `profiles_is_valid_true_lists_live_only`.
- Order and cap as `/profile`: `startDate` desc, ties ObjectIds first then `_id` desc, at most 1 000 (KD-90). Only
  `sort[startDate]` is accepted ([query.md](query.md#sorting)). `sort[startDate]=1` reverses the whole order, ties
  included (strings first, then `_id` asc, missing `startDate` first): t1scout's stated choice, since Nightscout's
  sort has no `_id` key and MongoDB leaves the tie order unspecified.
- Errors: a refused operator, server-side JavaScript, a bad date operand, an unknown field or an engine cap (binds,
  depth, list items) answers 400 (v1-profile-006; dates are t1scout's "400 not 500" rule). Any read failure answers
  500 `{"status":500,"message":"Unable to read profiles"}`.

Tests: `crates/t1scout/src/v1_profile_tests.rs` (`profiles_*`), `crates/t1scout-nightscout/src/v1/profile_tests.rs`
(error split, tie direction), `crates/t1scout-nightscout/src/v1_query/tests.rs` (`profile_sort_*`) and
`crates/t1scout-nightscout/src/profile/query_tests.rs` (field map, `/profiles` query plans).

## PUT `/profile`

| ID | Behaviour | Source |
|---|---|---|
| v1-profile-030 | Body: one object. `_id` 24-hex replaces that profile (`replaceOne` upsert, `srvCreated`/`identifier` carried). A non-hex `_id` → 400 `Invalid _id format`. **No `_id`** → a new ObjectId, i.e. inserts a new profile. | `api/profile:126-148`, `server/profile:94-132` |
| v1-profile-031 | Missing `created_at` → now; an existing `created_at` is kept as sent. | `server/profile:113-115` |
| v1-profile-032 | Response **200** with the saved object (not an array). | `api/profile:143` |

## t1scout notes on PUT

PUT `/api/v1/profile` is served behind the `v1.profile.write` flag, also with the `.json` suffix and a trailing slash.

- PUT needs `api:profile:update` and `api:profile:read`, checked before the body is read.
- The body is one object. An array answers **400**
  `{"status":400,"message":"Invalid profile payload","description":"Expected an object"}` (Nightscout answers 500;
  POST's description, `Expected an object or array of objects`, would ask for a shape PUT refuses). A scalar body
  is malformed JSON, as for every v1 write ([query.md](query.md)). A non-hex `_id` answers 400
  `{"status":400,"message":"Invalid _id format","description":"Must be 24-character hex string."}` (KD-57: no
  `Got: …`). `count` is ignored (v1-query-033).
- A `_id` that matches a stored profile (either hex case, soft-deleted included) replaces it in place, in one
  transaction: every field comes from the body, `srvCreated` is kept, `srvModified` is the new write stamp, the
  stored `identifier` is kept when the body has none, and a stored upper-case string `_id` becomes the ObjectId
  form, so one document remains, as after Nightscout's replace-then-delete. The body's `isValid` decides whether
  the profile is visible, also for a soft-deleted target. No `_id`, or an unknown one, inserts a new profile (with
  that `_id`).
- The answer is **200** with the stored document as one object, read back inside the write transaction. A missing
  `created_at` is set to now; a sent one is kept (normalised to UTC ISO). KD-52…58 and KD-91 apply as for POST.
- One `write` audit row per request.

Tests: `put_*` in `crates/t1scout/src/v1_profile_tests.rs` and `replace_v1_*` in
`crates/t1scout-nightscout/src/profile/tests.rs`.

## DELETE

| ID | Behaviour | Source |
|---|---|---|
| v1-profile-040 | `DELETE /profile/{id}`: `id` must be 24-hex, else 400 `Invalid _id format`. Deletes the profile in both id forms. Response is always **`200 {}`**, even if nothing was deleted or the delete failed. | `api/profile:169-179`, `server/profile:202-212` |
| v1-profile-041 | `DELETE /profile?keep=N` prunes: keeps the newest `N` profiles (default 100, allowed 10…10 000, else **400** `Invalid keep count` / `Must be a whole number between 10 and 10000.`) and deletes older ones, plus all without `startDate`. The order is `startDate` desc, then `_id` desc, over **every** profile, soft-deleted included (`find({})`); the row at position `N` is the boundary, and it and everything after it go. "Plus all without `startDate`" holds only when the total is over `N`: with at most `N` profiles there is no boundary and nothing is deleted, profiles without `startDate` included (`lib/server/profile.js` `prune`, pinned image `nightscout/cgm-remote-monitor:15.0.9@sha256:28ec928271a293745724f934df2ed9f2cddaf66442de734c2780662171b611a2`). Response `{"acknowledged":true,"deletedCount":N,"n":N}` (`{"deletedCount":0,"n":0}` when nothing to prune). | `api/profile:80-89,150-167`, `server/profile:214-257` |

## t1scout notes on DELETE

DELETE `/api/v1/profile/{id}` and DELETE `/api/v1/profile` (prune) are served behind the `v1.profile.write` flag,
also with the `.json` suffix and a trailing slash.

- Both need `api:profile:delete` and `api:profile:read`, checked before the path and the query string. Both validate
  `count` (`count=0` answers 400, v1-query-032) and never limit with it.
- `/profile/{id}` takes a 24-hex `_id` of either case and hard-deletes that profile, soft-deleted included
  (v1-query-091), with its stores and schedules. A non-hex `id` answers 400
  `{"status":400,"message":"Invalid _id format","description":"Must be 24-character hex string."}` (KD-57: no
  `Got: …`). Otherwise the answer is always **`200 {}`**: also when nothing matched, and when storage failed (the
  failure is logged). One `delete` audit row when a profile was deleted, none otherwise.
- DELETE `/api/v1/profile/current` answers like an unknown route (404): the static `current` path has no DELETE.
  Nightscout answers 400 `Invalid _id format`. No surveyed client sends it.
- Prune follows v1-profile-041. On a `startDate` tie with the boundary, only `_id`s of the boundary's type at or
  below it are deleted, as MongoDB `$lte` compares only same-type `_id`s: an ObjectId boundary keeps string `_id`s and
  a string boundary keeps ObjectIds. `keep` accepts one value of decimal digits (surrounding whitespace trimmed) in
  10…10 000; `1e2`, `0x10`, `20.0`, an empty, repeated or bracketed `keep` answer the 400 above (Nightscout's
  `Number()` accepts some of these). The boundary is read once, so a profile posted during the prune is kept. Rows are deleted in chunks of
  1 000, each in its own transaction with one `delete_by_filter` audit row; a failed chunk answers 500 `Mongo
  Error` and the chunks before it stay deleted, as `deleteMany`. Nothing to delete writes no audit row.

Tests: `delete_*`, `deletes_*` and `prune_*` in `crates/t1scout/src/v1_profile_tests.rs`,
`crates/t1scout-nightscout/src/profile/delete_tests.rs` (`prune_under_keep_keeps_missing_start_dates`,
`prune_keeps_the_newest_and_deletes_the_rest_and_missing_start_dates`, ties by `_id` type, chunks, query plans) and
`crates/t1scout-nightscout/src/v1/profile_tests.rs` (storage failures).

## Examples (generated data)

```http
POST /api/v1/profile HTTP/1.1
Content-Type: application/json

{"defaultProfile":"Synthetic","startDate":"2026-01-15T00:00:00.000Z","units":"mmol","store":{"Synthetic":{
 "dia":5,"timezone":"UTC","units":"mmol","carbratio":[{"time":"00:00","value":10,"timeAsSeconds":0}],
 "sens":[{"time":"00:00","value":2.5,"timeAsSeconds":0}],"basal":[{"time":"00:00","value":0.8,"timeAsSeconds":0}],
 "target_low":[{"time":"00:00","value":5,"timeAsSeconds":0}],"target_high":[{"time":"00:00","value":7,"timeAsSeconds":0}]}}}
```

Response: a one-element array with the document plus `created_at`, `srvModified`, `srvCreated`, `_id`.

```http
GET /api/v1/profile/current.json
```

Returns that document as an object (not an array).

## Translation (#129)

Store- and item-level unknown keys and Loop L7 / Trio T9 spellings round-trip in storage. KD-50 to KD-58 and KD-91
(ADR 0006) apply to POST; KD-52 to KD-58 and KD-91 apply to PUT too.

## Unknowns

- U-profile-1: Whether `/profile` and `/profiles` accept a `startDate` stored as a number in the 4-day window
  comparison (string bound vs number value never match in MongoDB). Assumed: numeric `startDate` profiles are
  invisible to plain `/profiles`. For t1scout this is answered by KD-52: a numeric `startDate` is stored as an instant
  and is visible to `/profiles`; the Nightscout question stays open.
