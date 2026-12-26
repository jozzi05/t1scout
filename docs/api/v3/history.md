# API v3: history and lastModified (incremental sync)

`GET /api/v3/{col}/history`, `GET /api/v3/{col}/history/{lastModified}` and `GET /api/v3/lastModified`. Shared
rules are in [conventions.md](conventions.md).

Citations: `path:line` at Nightscout **v15.0.9** (`c6a0d8e`); paths without `lib/` are relative to `lib/api3/`.
Below, `history.js` = `lib/api3/generic/history/operation.js`, `lastModified.js` =
`lib/api3/specific/lastModified.js`.

## GET `/{col}/history[/{lastModified}]`

| ID | Behaviour | Source |
|---|---|---|
| v3-history-001 | Permission `api:{col}:read`; for `settings` `api:settings:admin`. | `history.js:127-131` |
| v3-history-002 | Path form: `{lastModified}` is parsed as a date (v3-common-061): epoch ms, a numeric string, Unix seconds (any value below 946 684 800 000), ISO 8601 or RFC 2822. The filter is `srvModified` **>** that instant (strict). Unparsable or before 2000, e.g. `history/0` → **400** `Bad or missing Last-Modified header/parameter`. t1scout RFC 2822 parse follows KD-5 and KD-75. | `history.js:71-83`, `shared/dateTools.js:24-73` |
| v3-history-003 | Header form (no path parameter): the request header `Last-Modified` is required (missing → same 400), parsed as a JavaScript date, truncated to whole seconds; the filter is `srvModified` **≥** that instant. | `history.js:84-99` |
| v3-history-004 | Only documents with a stored `srvModified` can match: history does not back-fill it (unlike search and read). Every pinned writer stamps it (`lib/server/srv-dates.js`), so only records imported before that are invisible to history. | `history.js:29-35`, `lib/server/srv-dates.js:3-21` |
| v3-history-005 | Soft-deleted documents (`isValid: false`) **are included**; that is how clients learn about deletions. | `history.js:23` |
| v3-history-006 | Sort `srvModified` ascending only; `limit` as in search (default and maximum 1000, same 400); no `skip`; all other query parameters except `fields` are ignored. | `history.js:18-35,111-115`, `generic/collection.js:76-99` |
| v3-history-007 | Non-empty answer: **200** `{"status":200,"result":[…]}` with headers `Last-Modified: <HTTP date of the largest srvModified>` and `ETag: W/"<largest srvModified>"`. Same code for every collection. | `history.js:45-55` |
| v3-history-008 | Empty answer: **200** `{"status":200,"result":[]}` **without** `ETag` and `Last-Modified`. | `history.js:40-43` |
| v3-history-009 | `fields` works as in search (v3-search-052) and applies at storage level, where `srvModified` is not a kept system field: with `fields` that omit `srvModified` the headers become `ETag: W/"NaN"` and `Last-Modified: Invalid Date`. | `history.js:20,45-52`, `shared/fieldsProjector.js:64-79` |
| v3-history-010 | Documents are returned as stored plus `identifier` (v3-common-050); `srvCreated` is not back-filled. | `history.js:29-52`, `storage/mongoCollection/find.js:86-99` |
| v3-history-011 | Paging: a client passes the largest `srvModified` it received (the `ETag` value) as the next `{lastModified}`. As `srvModified` values never repeat (v3-common-053), a strict `>` cursor loses nothing at page boundaries. | `history.js:101-103`, `lib/server/srv-dates.js:23-31,53-58` |

## GET `/lastModified`

| ID | Behaviour | Source |
|---|---|---|
| v3-history-020 | Needs a valid token (401 otherwise) but no permission. Answer **200** `{"status":200,"result":{"srvDate":<server now, ms>,"collections":{"<col>":<ms>,…}}}`, always JSON. | `lastModified.js:68-89` |
| v3-history-021 | A collection is listed only when the caller has `api:{col}:read` (for `settings` too, not `admin`) and its value is non-null. Keys are collection names (`food`, not `foods`). | `lastModified.js:42-65` |
| v3-history-022 | Value: the `srvModified` of the document with the largest `srvModified` (soft-deleted documents count), or the latest fallback date when that is larger: entries' largest `date`; for devicestatus, food, profile, treatments the largest `created_at`, found by sorting the stored values (string order for strings) and converted with JavaScript `Date`. `settings` uses `srvModified` only. | `lastModified.js:13-39`, `storage/mongoCollection/index.js:69-78` |

## Examples (generated data)

```http
GET /api/v3/treatments/history/1768464000000?limit=500 HTTP/1.1
Authorization: Bearer <jwt>
```

```http
HTTP/1.1 200 OK
Last-Modified: Thu, 15 Jan 2026 08:00:05 GMT
ETag: W/"1768464005000"

{"status":200,"result":[
  {"eventType":"Meal Bolus","carbs":20,"insulin":2,"device":"synthetic-pump","app":"synthetic-uploader",
   "date":1768464000000,"utcOffset":0,"created_at":"2026-01-15T08:00:00.000Z",
   "identifier":"e674afa6-269e-50c3-ad8a-696143be12ed","srvModified":1768464004000,"srvCreated":1768464004000},
  {"eventType":"Note","notes":"synthetic","app":"synthetic-uploader","date":1768463900000,"utcOffset":0,
   "created_at":"2026-01-15T07:58:20.000Z","identifier":"00000000-0000-5000-8000-000000000001",
   "srvModified":1768464005000,"srvCreated":1768463950000,"isValid":false,"modifiedBy":"synthetic-subject"}]}
```

The next request is `GET /api/v3/treatments/history/1768464005000`. An empty page ends the round:

```json
{"status":200,"result":[]}
```

```http
GET /api/v3/lastModified
```

```json
{"status":200,"result":{"srvDate":1768464060000,"collections":{"devicestatus":1768464030000,
  "entries":1768464001000,"food":1768400000000,"profile":1768400000000,"treatments":1768464005000}}}
```

## Unknowns

- U-history-1: Header form with an unparsable `Last-Modified` gives a `NaN` filter value instead of a 400 (the
  `try` around `new Date()` never throws). What MongoDB returns for `srvModified >= NaN` (expected: nothing) must
  be confirmed by case.
- U-history-2: The `created_at` maximum in v3-history-022 comes from MongoDB's sort over mixed stored types
  (strings in different spellings or offsets, possibly BSON dates from imports). Which document wins in such a
  mix was not traced; settle by case with mixed values.
