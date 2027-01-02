# API v1: shared conventions and query language

Applies to every `/api/v1` resource ([entries](entries.md), [treatments](treatments.md),
[devicestatus](devicestatus.md), [profile](profile.md), [food](food.md), [activity](activity.md),
[status](status.md)).
Resource files only repeat what differs.

All citations are `path:line` in `nightscout/cgm-remote-monitor` at **v15.0.9**
(`c6a0d8ed65637bc90d3090e6e7a0f752041c57fd`). See [the README](../README.md#pinned-reference) for how to read them.

## Mounting and routing

| ID | Behaviour | Source |
|---|---|---|
| v1-query-001 | The v1 app is mounted at `/api/v1`; `/api/versions` (outside v1) lists `{version, url}` for `/api/v1` (`1.0.0`), `/api/v2`, `/api/v3`. | `lib/server/app.js:291-292`, `lib/api/root.js:10-18`, `lib/api/const.json:2` |
| v1-query-002 | Write routes (POST/PUT/DELETE) of every resource are only registered when an API secret is configured (`app.enabled('api')`). Without one they do not exist. | `lib/api/index.js:17-24`, e.g. `lib/api/entries/index.js:856` |
| v1-query-003 | Path matching is express default: case-insensitive, trailing slash optional (`/entries` = `/entries/`). | express 4.22.2 defaults (`package.json`); routes such as `lib/api/entries/index.js:864` |
| v1-query-004 | When the `cors` feature is enabled, every response gets `Access-Control-Allow-Origin` (default `*`), `-Methods: GET,PUT,POST,DELETE,OPTIONS`, `-Headers: Content-Type, Authorization, Content-Length, X-Requested-With`; `OPTIONS` answers 200 immediately. | `lib/server/app.js:210-223` |

**v1-query-002 differs:** t1scout registers each v1 write route when its legacy flag is served ([legacy-flags.md](../legacy-flags.md)), with or without an API secret. The caller still needs the write and the read permission; an access token works. Test: `writes_are_served_without_an_api_secret` (`crates/t1scout/src/v1_entries_tests.rs`).

**v1-query-003 in t1scout:** a trailing slash is optional, as in Nightscout: trailing slashes are trimmed (tower-http
`NormalizePath`) before the suffix rewrite and routing, so `/api/v1/entries/` is `/api/v1/entries` and
`/api/v1/entries/sgv/` is `/api/v1/entries/sgv`. The trim applies to every path, not only `/api`: `/socket.io/` is
served as `/socket.io`, and a UI file with a trailing slash (`/favicon.svg/`) answers that file. A gated route stays
unknown with or without the slash. Known difference: paths are **case-sensitive** (`/API/v1/Entries` is 404); no
surveyed client changes the case. Tests: `trailing_slash_paths_answer_like_the_bare_paths`,
`trailing_slash_on_a_gated_route_is_still_unknown` (`crates/t1scout/src/v1_entries_tests.rs`),
`file_with_trailing_slash_is_that_file_not_html` (`crates/t1scout/tests/ui.rs`).

Compatibility cases `v1-query-004-get` and `v1-query-004-options` pin Nightscout's recording. The harness resets only the collections a case seeds or calls, so these cases reset nothing. On t1scout they stay `t1scout.pending` until the compatibility stack can turn on legacy flags (#143). Then they switch to `t1scout.differs` with decision `docs/api/v1/query.md`. t1scout's CORS is proven by the router tests `cors_get_sets_allow_origin` and `cors_options_returns_200_with_three_headers_no_credentials`. Known differences:

| Difference | Nightscout | t1scout |
|---|---|---|
| CORS always on | only when `cors` is in `ENABLE` | always on. A LAN-only server with public read turned on can be read by any website the user visits in a browser without Private Network Access (Firefox, Safari). |
| Methods and headers | every response | only on `OPTIONS` preflight |
| Header-list spelling | `GET,PUT,POST,DELETE,OPTIONS` and `Content-Type, Authorization, Content-Length, X-Requested-With` | methods keep HTTP names; header names are lowercase; comma, no spaces |
| `OPTIONS` body | `"OK"`, `text/plain; charset=utf-8` | empty, no Content-Type |

## Format suffixes (`.json`, `.csv`, `.tsv`, `.txt`, …)

A suffix on the last path segment is stripped and turned into an `Accept` header before routing
(`lib/middleware/express-extension-to-accept.js:19-39`, installed for all of v1 at `lib/api/index.js:42-44`).

| ID | Behaviour | Source |
|---|---|---|
| v1-query-010 | Recognised suffixes: `json svg csv txt png html tsv` (lower-case names only). `/entries.json` routes as `/entries` with `Accept: application/json`; `.csv` → `text/csv`, `.tsv` → `text/tab-separated-values`, `.txt` → `text/plain`. `.JSON` and `.CSV` leave the path and `Accept` unchanged (the matcher is case-insensitive, the type lookup is not) and then 404. Any other suffix is left in the path. | `lib/api/index.js:42-44`, `lib/middleware/express-extension-to-accept.js:10-39` |
| v1-query-011 | The suffix only changes the `Accept` header. Only [entries](entries.md#formats) and [status](status.md) honour it; treatments, devicestatus, profile, food and activity always answer JSON, so `/treatments.csv` returns JSON. `GET /api/v1/activity` with no suffix recorded JSON ([v1-activity-011](activity.md#get-activity)). | `lib/api/treatments/index.js:79`, `lib/api/devicestatus/index.js:120,136`, `lib/api/profile/index.js:50,61`, `lib/api/food/index.js:27`, `lib/api/activity/index.js:70` |
| v1-query-012 | The suffix may sit on any segment that ends the path, e.g. `/entries/sgv.json`, `/entries/current.json`, `/profile/current.json`. | `lib/middleware/express-extension-to-accept.js:22,36` (matches `req.path`) |

## Query string parsing

| ID | Behaviour | Source |
|---|---|---|
| v1-query-020 | Query strings are parsed by express's default "extended" parser (`qs` 6.16.0): `find[sgv][$gte]=100` becomes `{find: {sgv: {$gte: "100"}}}`. Every value arrives as a **string**; types come only from the coercion rules below. | no `query parser` override in `lib/server/app.js`; `package.json` (`qs` 6.16.0) |
| v1-query-021 | Auth parameters `token` and `secret` are ordinary query keys. They are not part of `find`, but they count as "extra parameters" for the in-memory shortcuts of treatments and devicestatus (those then read from the database). | `lib/api/treatments/index.js:90`, `lib/api/devicestatus/index.js:105-113` |

## `count`

One middleware validates `count` for every v1 route before any router runs (`lib/api/index.js:116-141`),
using `lib/server/count.js`.

| ID | Behaviour | Source |
|---|---|---|
| v1-query-030 | Absent or empty `count` (`count=`) means "endpoint default" and is never an error. Defaults: entries 10, treatments 100 (1000 if `find` is present), devicestatus 10, `/profile` and `/profiles` 10, food: no limit. | `lib/server/count.js:55-57`; `lib/constants.json:8-9`; per-resource files |
| v1-query-031 | On GET/HEAD a `count` that is not a whole number ≥ 0 (`abc`, `-3`, `1e2`, `1.5`, `0x10`, above 2^53) is refused: **400** `{"status":400,"message":"Bad count","description":"count must be a whole number of documents, 0 or greater"}`. Surrounding whitespace is allowed (`" 5 "` = 5). | `lib/api/index.js:64-70,136-138`, `lib/server/count.js:22-34` |
| v1-query-032 | On DELETE a `count` that is not a whole number ≥ 1 (including `0`) is refused with 400 and description `count must be a whole number of documents, 1 or greater`. A valid DELETE `count` does **not** limit how many records are deleted (see each resource). | `lib/api/index.js:123-128` |
| v1-query-033 | POST and PUT ignore `count` entirely, valid or not. | `lib/api/index.js:130-132` |
| v1-query-034 | oref0 compatibility: `count=<digits>?<anything>` (a second `?` inside the value) is read as `<digits>`, and the response carries `Deprecation: true` and `Warning: 299 - "a count followed by other text is deprecated (API_V1_COUNT_LEADING_NUMBER) …"`. Disabled by `API_V1_COUNT_LEADING_NUMBER=false` (then 400). | `lib/api/index.js:88-104`, `lib/server/count.js:69-75`, `lib/server/env.js:111` |
| v1-query-035 | `count=0` (any number of zeros) on a read: if `find` bounds one date field from **both** sides (`$gt`/`$gte` and `$lt`/`$lte` on one of `date dateString created_at mills sysTime startDate srvCreated srvModified`), it becomes "no limit" (`2147483647`); otherwise it is dropped and the endpoint default applies. Both carry `Deprecation: true` and a `Warning: 299 - "count=0 is deprecated (API_V1_COUNT_ZERO_WINDOW) …"` header. | `lib/api/index.js:106-113`, `lib/server/count.js:79-106`, `lib/server/env.js:112` |
| v1-query-036 | With `API_V1_COUNT_ZERO_WINDOW=false`, `count=0` reaches the storage layer and answers `[]` (never "all documents"). | `lib/server/count.js:123-129`, `lib/api/devicestatus/index.js:87-88` |
| v1-query-037 | There is no upper cap on `count` other than the safe-integer check; `count=100000` is accepted. | `lib/server/count.js:22-34` |

## `find[...]` filters

`find` is turned into a MongoDB filter by `lib/server/query.js:290-321`. Steps, in order:

1. Refuse server-side JavaScript (`$where`, `$function`, `$accumulator`) anywhere: `lib/storage/assert-no-query-javascript.js:15-20`.
2. Refuse operators outside the allowlist: `lib/server/query-operator-allowlist.js:72-90,105-134`.
3. Coerce field values to the declared type (`lib/server/query.js:336-360,407-444`, `lib/server/query-coercion.js:90-128`).
4. Add the default date window if no date constraint is present (`lib/server/query.js:121-139`).
5. Rewrite `_id` values (`lib/server/query.js:146-207`), then read `$exists` operands as booleans (`lib/server/query.js:259-288`).
6. Add the soft-delete filter (`lib/server/soft-deleted.js:34-43`).

| ID | Behaviour | Source |
|---|---|---|
| v1-query-040 | Equality: `find[type]=sgv` → `{type: "sgv"}` (after coercion). | `lib/server/query.js:411-414` |
| v1-query-041 | Field operators allowed: `$eq $ne $gt $gte $lt $lte $in $nin $regex $options $exists $type`. Top-level logical operators allowed: `$and $or`. | `lib/server/query-operator-allowlist.js:72-78` |
| v1-query-042 | Any other operator (e.g. `$nor`, `$elemMatch`, `$expr`, `$not` on a field) → **400** `{"status":400,"message":"Query operator <op> is not supported by the Nightscout API v1 <query\|field filter>. Supported operators: $and $or (top level), $eq $ne $gt $gte $lt $lte $in $nin $regex $options $exists $type (on a field)."}` (no `description`). | `lib/server/query-operator-allowlist.js:80-90`, `lib/api/shared/query-error.js:25-32` |
| v1-query-043 | `$where`, `$function`, `$accumulator` → **400** `{"status":400,"message":"Server-side JavaScript is not allowed in database queries"}`. | `lib/storage/assert-no-query-javascript.js:15-20`, `lib/api/shared/query-error.js:25-32` |
| v1-query-044 | Values under a field whose schema type is `number`/`integer` are converted with `parseFloat` (bounds keep fractions; unparsable → `NaN`). `boolean` fields accept `true`/`false` (case-insensitive), other spellings stay strings. Fields with no declared type stay **strings**: `find[direction]=Flat` is a string match, but so is `find[someUntypedNumber]=5`. Type table: `lib/server/query-coercion.json` (generated). | `lib/server/query-coercion.js:90-128`, `lib/server/query-coercion.json` |
| v1-query-045 | Collections with a schema keep a legacy numeric reading of `date` and `sgv` when the schema does not type them. Profile opts out (`walker: {}`). | `lib/server/query.js:52-64,81-89`, `lib/server/profile.js:153-157` |
| v1-query-046 | Operands of `$exists` are read as booleans from `true`/`1`/`false`/`0` (case-insensitive) on every field; any other spelling, including empty, is passed through unchanged (MongoDB treats any string as true). | `lib/server/query.js:243-288` |
| v1-query-047 | Operands of `$regex`, `$options` are never coerced. A digits-only `$type` operand becomes a number (BSON type code); aliases (`"number"`) pass through. | `lib/server/query-coercion.js:29-79`, `lib/server/query.js:426-436` |
| v1-query-048 | `$in`/`$nin` list items are coerced item by item (`find[sgv][$in][]=100&find[sgv][$in][]=120`). | `lib/server/query-coercion.js:138-146` |
| v1-query-049 | Nested fields use dotted keys: `find[uploader.battery][$lt]=20`. Coercion types are looked up by the full dotted name. | `lib/server/query-coercion.js:118-128` |

## Default date window and date handling

| ID | Behaviour | Source |
|---|---|---|
| v1-query-060 | If the filter has no constraint on the collection's date field and no `dateString` key, and no `_id`, a window `dateField >= now − 4 days` is added (`deltaAgo` = `2 × TWO_DAYS` = 345 600 000 ms). This applies to reads, counts **and deletes**. Date fields: entries `date` (epoch ms number), treatments/devicestatus/activity `created_at` (ISO string), profile `/profiles` `startDate` (ISO string). | `lib/server/query.js:14,46-50,121-139,308-310`, `lib/server/activity.js:160-163` |
| v1-query-061 | For entries the added bound is a number (`useEpoch`); for the others it is an ISO-8601 UTC string compared as a string. | `lib/server/query.js:134-137`, `lib/server/entries.js:254` |
| v1-query-062 | Operands on the date field are normalised: numbers and numeric strings are left as they are; other strings are parsed with `moment` and rewritten to `toISOString()` (UTC, milliseconds, `Z`). `$in`/`$nin` lists are normalised per item. | `lib/server/query.js:95-111,121-131` |
| v1-query-063 | A positive UTC offset whose `+` was decoded to a space (`2026-01-15T10:00:00 02:00`) is repaired to `+02:00` before parsing. | `lib/server/query.js:100-101` |
| v1-query-064 | A date operand moment cannot parse throws `Cannot parse <value> as a valid ISO-8601 date`. This is a plain error, not a validation error, so it is answered as each resource's **500** (see resources). | `lib/server/query.js:103-108` |
| v1-query-065 | Only the configured date field is normalised. `dateString`, `sysTime`, `mills` etc. are compared exactly as sent (string vs string). A `find[dateString]` constraint still suppresses the default window. | `lib/server/query.js:121-133` |
| v1-query-066 | A numeric string on an ISO-string date field (`find[created_at][$gte]=1768464000000`) stays a **string** and is compared lexicographically with ISO strings. | `lib/server/query.js:95-98`; `created_at` is not in `lib/server/query-coercion.json` |

## `_id` in filters

| ID | Behaviour | Source |
|---|---|---|
| v1-query-070 | `find[_id]=<24 hex>` (either case) becomes an ObjectId and is widened to match the id stored as ObjectId, as lower-case hex string, or as the caller's spelling. | `lib/server/query.js:195-198`, `lib/server/object-id-forms.js:81-113` |
| v1-query-071 | With `UUID_HANDLING` on (default), `find[_id]=<UUID>` becomes `$or: [{identifier: <uuid>}, {_id: <uuid>}]`. Any other string is matched as-is (usually no result). Activity `queryOpts` has no `uuidHandling`, so a UUID `_id` on activity is a plain `_id` match ([v1-activity-009](activity.md#get-activity)). | `lib/server/query.js:151-161,200-206`, `lib/server/env.js:102`, `lib/server/activity.js:160-163` |
| v1-query-072 | A filter containing `_id` skips the default date window. | `lib/server/query.js:308-310` |

## Sorting

| ID | Behaviour | Source |
|---|---|---|
| v1-query-080 | `sort[<field>]=<dir>` is passed to MongoDB `.sort()` as a string for entries, treatments and devicestatus; only `/profiles` maps `'1'` → 1 and anything else → −1. Defaults: entries `{date:-1}`, treatments/devicestatus `{created_at:-1}`, profiles `{startDate:-1,_id:-1}`. | `lib/server/entries.js:32-34`, `lib/server/treatments.js:282`, `lib/server/devicestatus.js:203-205`, `lib/server/profile.js:166,179-193` |
| v1-query-081 | Entries re-sort the result newest-first in the API layer, so `sort` only changes which documents a `count` selects, not the output order. | `lib/api/entries/index.js:150-159` |

t1scout: POST and DELETE ignore `sort` (Nightscout's insert and `deleteMany` take none). Tests: `delete_ignores_sort`,
`post_ignores_count_and_sort`.

t1scout on entries reads: only `sort[date]` is accepted, with the directions the MongoDB driver Nightscout installs
accepts (mongodb 5.9.2 `src/sort.ts:35-50`): `1`, `asc`, `ascending`, `-1`, `desc`, `descending`, in any case. Any other
direction answers **400** (Nightscout: 500 from the driver, our "400 not Mongo 500" rule below). Any other `sort` key,
or a second `sort` key, answers **400** (Nightscout: 200, sorted by that field). Ascending selects at most 1 000 rows
(KD-89). Tests: `sort_date_accepts_every_driver_spelling_in_any_case`, `sort_refuses_other_directions_fields_and_shapes`,
`ascending_selects_the_oldest_and_answers_newest_first`, `ascending_is_one_page_at_most`, `bad_sort_is_a_400`.

t1scout on devicestatus reads: only `sort[created_at]` is accepted, with the same driver directions; any other
direction, any other `sort` key or a second one answers **400** `sort supports only one sort[created_at] key, …`.
Ascending answers oldest first and is not capped (devicestatus has no `Last-Modified`, v1-devicestatus-007). Tests:
`plan_read_sort_created_at_both_directions`, `plan_read_sort_other_field_is_400`,
`plan_read_sort_refusal_names_sort_created_at`, `plan_read_ascending_is_not_capped`,
`sort_created_at_ascending_oldest_first`.

t1scout on `/profiles`: only `sort[startDate]` is accepted, read as Nightscout's `query_sort` does: exactly `1` is
ascending, any other value descending (v1-profile-004). Any other `sort` key, a nested key or a second `sort` key
answers **400** `sort supports only one sort[startDate] key` (Nightscout: 200, sorted by that field). Ascending
reverses the whole order, ties included ([profile.md](profile.md#t1scout-notes-on-profiles)). Tests:
`profile_sort_reads_start_date_with_any_value`, `profile_sort_refuses_other_and_nested_keys`,
`profiles_other_sort_key_is_400`.

t1scout on treatments reads: only `sort[created_at]` is accepted, with the same driver directions as entries. Any
other direction, any other key or a second key answers **400** `sort supports only one sort[created_at] key, …` (the
entries message names `sort[date]`). Unlike entries, the answer keeps the requested order
(Nightscout has no re-sort for treatments), so ascending answers oldest first. Ascending selects at most 1 000 rows
(KD-89). Tests: `sort_created_at_accepts_every_driver_spelling`, `sort_refuses_other_fields_for_the_collection`,
`sort_refusal_names_the_collection_sort_key`, `sort_created_at_ascending_answers_oldest_first`, `sort_other_field_is_400`,
`plan_read_ascending_is_one_page_at_most`.

## Soft-deleted records

| ID | Behaviour | Source |
|---|---|---|
| v1-query-090 | Reads hide records with `isValid: false` (deleted through API v3 or the websocket) by adding `isValid: {$ne: false}`, unless `find` names `isValid` itself (`find[isValid]=false` lists them). Activity is an exception: the default read includes `isValid: false` ([v1-activity-005](activity.md#get-activity)). On activity, `find[isValid]=false` recorded **200** `[]` ([v1-activity-006](activity.md#get-activity)). In t1scout entries, devicestatus, treatments and `/profiles` map `isValid`. | `lib/server/soft-deleted.js:23-43`, `lib/server/activity.js:115-136` |
| v1-query-091 | DELETE is not filtered: it also removes soft-deleted records that match. | `lib/server/soft-deleted.js:20-21`, e.g. `lib/server/entries.js:249-262` |

## Write payloads

| ID | Behaviour | Source |
|---|---|---|
| v1-query-100 | Bodies are parsed as JSON (`application/json`; limit 50 MB for entries and treatments, 1 MB elsewhere), URL-encoded (1 MB, `extended`), or raw (1 MB). Gzip (`Content-Encoding: gzip`) is inflated first: body-parser 1.20.6 `lib/read.js` `contentstream` (npm tarball `https://registry.npmjs.org/body-parser/-/body-parser-1.20.6.tgz`, integrity `sha512-p5tAzS57i5MV9fZFDj9LeIiTZEufbSe2eDozP+ElheSUq1m74CRq1jI4mYNDdVs9vQztXFLuk/Gd6BWTdwRJ5g==`) lower-cases the encoding, accepts `deflate`, `gzip` and `identity`, and answers anything else with **415** `unsupported content encoding "<enc>"`. | `lib/middleware/index.js:14-32`, `lib/api/entries/index.js:47-49`, `lib/api/treatments/index.js:17-19`; body-parser 1.20.6 `lib/read.js` |
| v1-query-101 | Entries, activity, devicestatus and food accept one object or an array of objects, at most 10 000 items: more → **400** `Too many <entries\|activity records\|devicestatus records\|food records>` (`Too many activity records` for activity), description `Maximum records per request: 10000`; a body that is neither → **400** `Invalid <entries\|activity\|devicestatus\|food> payload` (`Invalid activity payload` for activity), description `Expected an object or array of objects`. Nightscout treatments and profile do not apply this check. t1scout applies the 10 000 cap to treatments as well (KD-29): more → **400** `Too many treatments`. | `lib/api/shared/write-payload.js:6,24-42`, `lib/api/activity/index.js:77-83` |
| v1-query-102 | String leaves of every stored document pass an HTML sanitiser (`sanitize-html`, default allow-list plus `img`); strings without markup are unchanged. A document exceeding 10 240 objects / 51 200 properties / depth 1024, or 64 KiB of markup-bearing text, is rejected (error → the resource's 500). | `lib/server/purifier.js:48-58,85-104,136-193`, `lib/server/storage-purifier.js:6-21` |
| v1-query-103 | The server stamps `srvModified` (epoch ms, strictly increasing per process) on every write and `srvCreated` when it inserts. Client-sent values are replaced. | `lib/server/srv-dates.js:61-75,82-97` |
| v1-query-104 | Malformed JSON → **400** from the body parser via the final error handler: `{"error":{"message":"<parser message>","status":400}}` when JSON is acceptable, otherwise HTML or text. Body over the limit → **413** the same way. | `lib/server/error-handler.js:14-31,60-78`, `lib/server/app.js:390` |

A JSON scalar (`5`, `"abc"`, `true`, `null`) or a whitespace-only body is a parser error too (body-parser strict
mode, `lib/types/json.js:40,85-91` of body-parser 1.20.6, the version 15.0.9 locks), answered like v1-query-104; an
empty body parses to `{}` (`json.js:78-83`), and one leading BOM is ignored (iconv-lite 0.4.24
`lib/bom-handling.js:39-40`).

Top-level `token` and `secret` in a written document are body credentials ([auth-secret-007](../auth.md#api-secret),
[auth-v1-002](../auth.md#api-v1-and-v1-under-apiv2)): t1scout never stores or returns them, in every document of a body and whatever
the request's credential source; Nightscout strips only some of them ([ADR 0006](../../adr/0006-storage-schema.md)
KD-97).

t1scout's write errors (ADR 0006 §3 steps 1-6, [§8](../../adr/0006-storage-schema.md#8-known-differences-from-nightscout)
KD-10…KD-16). `[i]` is the document's index in an array body; a single-object body has no index:

| Error | Answer |
|---|---|
| Malformed JSON, a scalar or whitespace-only body, a body that isn't valid UTF-8 (KD-15; Nightscout reads bad bytes as U+FFFD), or a number beyond the double range such as `1e400` (KD-16; Nightscout reads ±Infinity) | **400** `{"error":{"message":"malformed JSON at line 1 column 9","status":400}}`: v1-query-104's shape with t1scout's own message (KD-13) |
| Body that cannot be read (corrupt or truncated gzip, or an aborted upload) | **400** `{"error":{"message":"invalid request body","status":400}}`: v1-query-104's shape with t1scout's own message, listed next to KD-13. The cases are not distinguished. |
| Inflated body over 16 MiB, or a chunked stream over the 16 MiB wire cap | **413** `{"error":{"message":"request entity too large","status":413}}` (Nightscout raw-body text, v1-query-104 shape) |
| More than 1 048 576 JSON values in the body (ADR §7) | **400** `{"status":400,"message":"Bad Request","description":"request body has more than 1048576 JSON values"}` |
| Depth / objects / properties per document (ADR §7; Nightscout's 500 in v1-query-102) | **400** `…,"description":"document [3] nests deeper than 32 levels"}` (`has more than 10240 objects`, `has more than 51200 properties`) |
| Markup budget (ADR §7; Nightscout charges 64 KiB per document and answers 500) | **400** `…,"description":"document [i] has more than 65536 markup-bearing text units"}`. t1scout charges 64 KiB per request (KD-83). Recorded case `v1-query-102-markup-budget`. |
| `extra` caps (ADR §7) | **400** `…,"description":"document [2]: unknown fields in loop exceed 131072 bytes"}` |
| A modelled field that can't be cast | **400** `…,"description":"bad value in field [0].sgv: expected a number"}`; `bad value in field [3]: invalid value` when array element 3 isn't an object (treatments and profile, which skip v1-query-101's check), `bad value in field [0]: required field <name> is missing` for a field the DTO requires |

t1scout request-layer known differences (gzip, body size, encoding):

| Difference | Nightscout | t1scout |
|---|---|---|
| Body size after inflate | 50 MB entries/treatments, 1 MB elsewhere (v1-query-100) | 16 MiB on every route (ADR 0006 §7) |
| Wire `Content-Length` over the cap | Nightscout's JSON 413 | **413** `text/plain` `length limit exceeded` |
| `Content-Encoding: deflate` | accepted | **415** |
| `Content-Encoding` spelling | case-insensitive (`GZIP` accepted) | exact `gzip` / `identity`; `GZIP` is **415** |
| Unknown `Content-Encoding` body | `unsupported content encoding "<enc>"` | empty body, `Accept-Encoding` listing `gzip` |

The 16 MiB cap and gzip inflate are router-wide on purpose (one user, one place for the layers). Later native routes with small bodies (sign-in, settings) set a smaller route-level body limit in their own issues.

These notes apply once POST `/api/v1/entries` is served by t1scout:

| Error | Answer |
|---|---|
| More than 10 000 entries (v1-query-101) | **400** `{"status":400,"message":"Too many entries","description":"Maximum records per request: 10000"}` |
| Body that is neither one object nor an array of objects (v1-query-101) | **400** `{"status":400,"message":"Invalid entries payload","description":"Expected an object or array of objects"}` |
| Unparsable or out-of-range entries `date` / `dateString` (KD-32, KD-8) | **400** `…,"description":"bad value in field dateString: expected a date"}` (array: `[i].dateString`) |

These notes apply once POST/PUT `/api/v1/treatments` is served by t1scout:

| Error | Answer |
|---|---|
| More than 10 000 posted treatments (KD-29) | **400** `{"status":400,"message":"Too many treatments","description":"Maximum records per request: 10000"}` |
| A modelled field that can't be cast, including uncastable `Number()` fields (KD-71) | **400** v1-query-110 `bad value in field …` |
| Unparsable or out-of-range treatment `date` (KD-33, KD-8) | **400** `…,"description":"bad value in field date: expected a date"}` (array: `[i].date`) |
| PUT body that is an array (KD-74) | **400** `bad value in the document: invalid value` |

## Errors and status codes (common)

| ID | Behaviour | Source |
|---|---|---|
| v1-query-110 | Most handled errors use `{"status": <code>, "message": <title>, "description": <detail>}`. `description` may be a serialised error object (often `{}`). | `lib/middleware/send-json-status.js:4-15` |
| v1-query-111 | Query-validation errors use `{"status":400,"message":<text>}` without `description`. | `lib/api/shared/query-error.js:25-32` |
| v1-query-112 | Unhandled errors passed to `next(err)` end in the final handler: status from the error (default 500), body `{"error":{"message":"Internal Server Error","status":500}}` for JSON clients. | `lib/server/error-handler.js:14-31,49-78` |
| v1-query-113 | DELETE result bodies are the MongoDB result with both counters: `{"acknowledged":true,"deletedCount":N,"n":N}`. | `lib/api/shared/delete-status.js:3-18` |
| v1-query-114 | Conditional GET: entries, treatments and activity set `Last-Modified` and answer **304** when `If-Modified-Since` is not older than the newest returned record. Activity recorded `Last-Modified` on the Reporter GET ([v1-activity-001](activity.md#get-activity)) and **304** with `Last-Modified` when `If-Modified-Since` matched the setup row ([v1-activity-012](activity.md#get-activity)). Devicestatus, profile and food do not. (KD-84) | `lib/api/entries/index.js:95-123,161-183`, `lib/api/treatments/index.js:34-77`, `lib/api/activity/index.js:29,40-68` |

## Auth

Every route checks one permission string (Shiro-style). Failure → **401**
`{"status":401,"message":"Unauthorized","description":"Invalid/Missing"}` (`lib/authorization/index.js:275-295`).
How credentials are resolved (`api-secret` header, `token`/`secret` query, JWT) is specified in
[auth.md](../auth.md) (issue #16). Read permission checks run as router middleware, so **writes need the read
permission as well as the write one** (e.g. `lib/api/entries/index.js:58`).

## Unknowns

- U-query-1: Whether MongoDB driver 5.9 accepts every string sort direction sent by clients (`1`, `-1`, `asc`,
  `desc`) without error. Code passes the raw string (v1-query-080). Verify against the pinned container.
- U-query-2: `qs` limits (depth 5, array limit 20, 1000 parameters) apply to `find`; behaviour for clients that
  exceed them (e.g. `$in` with more than 20 items becomes an object) is not traced. Verify if any client does it.
- U-query-3: Exact `description` content of 500 `Mongo Error` responses for real database errors (serialised
  driver error). Treat as opaque; cases should only assert status and `message`.
- U-query-4: Response when a `count` is accepted but exceeds MongoDB's 32-bit limit (`count=3000000000`).
- `$in` / `$nin` with 21–50 items: Nightscout's `qs` `arrayLimit` 20 is U-query-2 / U-xdrip4ios-1. t1scout accepts up to 100 items.

## t1scout query language

These notes apply to every v1 route that calls the `find` parser (entries GET and DELETE, devicestatus GET and
DELETE, treatments GET, GET `/profiles`). Nightscout rows above stay the compatibility baseline.

- `+` in a query value is decoded as a space (Trio `Temporary+Target`, urchin `Temp+Basal`).
- A stray `'` in a value is kept. `find[device]=a'` does not match `a`.
- `$not` is refused with v1-query-042 (**400**), as in Nightscout. Richer operators are left for t1scout's own future API, not added to v1.
- Unparsable `find[date]` (`NaN`) and unparsable date operands answer **400**, not Nightscout's 500 (v1-entries-008, v1-query-064). The message does not include the raw value.
- `created_at`, `dateString` and other NsDate fields are compared as **instants**, not as ISO strings (v1-query-065, v1-query-066).

Known differences:

| Difference | Test |
|---|---|
| Typed columns are coerced at every depth, including `$and` / `$or` branches. | F1, F2, F2b |
| A non-finite number (`Infinity`, `1e400`) answers 400. | F4 |
| A boolean other than `true`/`false` answers 400. | b15 |
| `$type` answers 400. | b7 |
| Parameter, depth and array caps answer 400. | a12, b12 |
| Fractional Instant bounds: `$gte`/`$lt` ceil, `$gt`/`$lte` floor; `$eq`/`$in` drop the item; `$ne`/`$nin` drop the item. | F4, C35 |
| `created_at` equality is an Instant compare. | F7 |
| KD-1 on NsDate query operands: a numeric string is epoch ms only at or after `946684800000`. Upstream compares a numeric string on `created_at` as a string (`query.js:96-97`). `find[created_at][$gte]=120` → 400. NsNumber `date` has no 2000 floor. | F7 |
| RFC 2822 NsDate operands follow KD-5 (civil year below 1950 answers 400) and KD-75 (jiff parse of malformed and obsolete forms). Well-formed HTTP dates keep Nightscout's instant. | c22 |
| Date operands are still coerced and range-checked when `_id` is present. Upstream skips date normalisation when `_id` is set (`query.js:308`). | F7 |
| `dateString` is compared as Instant. | C25 |
| `find[dateString]=abc` and `find[dateString][$gte]=abc` answer 400 `BadDate`. Nightscout answers 200 `[]`. | C25, C36 |
| `$regex` on an Instant field answers 400 (`InvalidQuery::Operator`, KD-23). | C40 |
| `$exists` on `date` is emitted as `Exists` (upstream 500: `normalizeDate` throws). The 4-day window is not added. | C41 |
| The default window bound is `Value::Instant` (`date >= now − 345600000`). Falsy top-level date-field equality (`find[date]=`, `find[date]=0`, `find[date]=abc`, empty `created_at`) is dropped and the window is added. Empty top-level `find[_id]=` and `find[dateString]=` keep the window and match nothing (`Or[]`), as upstream. | C20, C36, F6 |
| `$or` that mentions `date` or `dateString` only inside a branch still gets the window (U-trio-1). | F2b, C34 |
| UUID `_id` `$eq` becomes `Or[identifier Eq, _id Eq]`, including the operator form `find[_id][$eq]=<uuid>` (Nightscout widens only the bare string). A user top-level `$or` is ANDed with that rewrite. | C28, F6 |
| 24-hex `_id` is compared on the case-folded lookup key. | C27, F6 |
| Empty value on a typed non-date field (`find[sgv]=`, `find[is_cal]=`) answers 400 `BadValue`. | K1 |
| `isValid: true` means live rows. `find[isValid][$exists]=true` lists every row (`Visibility::All`). `find[isValid][$exists]=false` lists no rows: the live expression is never missing. Nightscout treats a missing `isValid` as not existing, so `$exists=false` matches live documents. Entries, devicestatus, treatments and `/profiles` map `isValid`. | K2 |
| Treatments slash-regex under `$eq` / `$ne` becomes `Regex` / `Not(Regex)`. Flags other than `i` answer 400. | K3 |
| JavaScript-operator refusal walks `$eq` / `$ne` / `$in` / `$nin` values. | K4 |
| A predicate object with only plain keys (`find[a][b]=1`) answers 400 `UnknownField`. | K5 |
| Unclosed `find[a][b` and leftover `find[a]x` are ignored. `find[constructor]` / `find[toString]` are kept (Nightscout `qs` drops the prototype names). | a13 |
