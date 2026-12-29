# API v3: shared conventions

Applies to every `/api/v3` route: the generic collection operations ([search](search.md),
[documents](documents.md), [history](history.md)) and the specific routes ([status](status.md),
[lastModified](history.md#get-lastmodified)). Operation files only repeat what differs.

Citations: `path:line` in `nightscout/cgm-remote-monitor` at **v15.0.9**
(`c6a0d8ed65637bc90d3090e6e7a0f752041c57fd`). **A path without a `lib/` prefix is relative to `lib/api3/`**
(`const.json:36` = `lib/api3/const.json:36`); other paths are given in full (`lib/server/srv-dates.js:53`).

## Mounting and configuration

| ID | Behaviour | Source |
|---|---|---|
| v3-common-001 | The v3 app is mounted at `/api/v3`, always: unlike v1 writes (v1-query-002) it does not depend on an API secret being configured. `/api/versions` lists it as `3.0.5`. | `lib/server/app.js:233,294`, `lib/api/root.js:15`, `const.json:2` |
| v3-common-002 | Collections: `devicestatus`, `entries`, `food`, `profile`, `settings`, `treatments`. The URL name is fixed (`food`, singular); the storage collection name follows the v1 `*_COLLECTION` settings. | `index.js:67`, `generic/setup.js:34-104` |
| v3-common-003 | Routes per collection, registered in this order: `GET /{col}`, `POST /{col}`, `GET /{col}/history`, `GET /{col}/history/{lastModified}`, `GET /{col}/{identifier}`, `PUT /{col}/{identifier}`, `PATCH /{col}/{identifier}`, `DELETE /{col}/{identifier}`. Because `history` is matched first, a document whose identifier is `history` cannot be read with GET. | `generic/collection.js:40-70` |
| v3-common-004 | Specific routes: `GET /version`, `GET /lastModified`, `GET /status`. `GET /test` exists only when the express env is `development`/`test` or `CI` is set (not part of the contract). | `index.js:76-97` |
| v3-common-005 | Any other path or method (e.g. `PUT /entries`, `GET /foods`) → **404** `{"status":404,"message":"Bad operation or collection"}`. | `index.js:108-110`, `const.json:40` |
| v3-common-006 | Environment switches, read once at start. Values `on`/`true` and `off`/`false` (any case) become booleans; the name is also looked up in lower case and with the `CUSTOMCONNSTR_` prefix. | `index.js:20-34,69-72`, `generic/collection.js:32` |
| v3-common-007 | Express' automatic `ETag` is off and `X-Powered-By` is removed for all v3 responses. The only `ETag` is the one [history](history.md) sets. | `index.js:55-60` |
| v3-common-008 | `/api/v3/swagger-ui-dist…` redirects **307** to `../../../api3-docs` (bundled swagger UI). | `index.js:104-106` |

CORS is applied by the outer app, as for v1 (v1-query-004 in [v1/query.md](../v1/query.md)).

| Variable | Default | Effect | Source |
|---|---|---|---|
| `API3_SECURITY_ENABLE` | `true` | `false` makes every request admin, no token needed ([v3-common-044](#authentication-and-permissions)). | `const.json:3`, `security.js:15-19` |
| `API3_DEDUP_FALLBACK_ENABLED` | `true` | Enables the per-collection fallback dedup fields ([v3-doc-004](documents.md#create-post-col)). | `const.json:4`, `generic/collection.js:31` |
| `API3_CREATED_AT_FALLBACK_ENABLED` | `true` | `created_at` as date source and `created_at` rewrite ([v3-common-060](#document-model)). | `const.json:5`, `generic/collection.js:179-197` |
| `API3_MAX_LIMIT` | `1000` | Default and maximum `limit`. | `const.json:6`, `generic/collection.js:76-99` |
| `API3_AUTOPRUNE_<COLLECTION>` | unset | Days to keep; see v3-common-070. | `generic/collection.js:32,137-169` |

## Request bodies

| ID | Behaviour | Source |
|---|---|---|
| v3-common-010 | Bodies are parsed as JSON for every route, before authentication, with a limit of 50 MiB (52 428 800 bytes). | `index.js:40-42` |
| v3-common-011 | A body-parser error (malformed JSON, over the limit), including a JSON scalar or whitespace-only body (body-parser strict mode), answers **500** `{"status":500,"message":"Internal Server Error"}`, also for unauthenticated requests. | `index.js:42-47`, `const.json:43` |
| v3-common-012 | Write operations take exactly one JSON object. A missing body, a body that is not JSON (`Content-Type` other than JSON) or `{}` (an empty body parses to `{}`) → **400** `Bad or missing request body`; a non-empty array passes that check and fails validation later ([v3-doc-001](documents.md#create-post-col)). | `generic/create/operation.js:21-23`, `generic/update/operation.js:19-21`, `generic/patch/operation.js:21-23` |
| v3-common-013 | String values in written documents are HTML-sanitised by the same purifier as v1 (v1-query-102) for `devicestatus`, `entries`, `food`, `profile`, `treatments`. **`settings` documents are not sanitised.** Keys are not changed. t1scout settings PUT keeps markup in extra/app fields. | `shared/writePurifier.js:3-27`, `lib/server/purifier.js:136-193` |

Known differences (t1scout) in request bodies, each described in
[ADR 0006 §8](../../adr/0006-storage-schema.md#8-known-differences-from-nightscout):

- A body-parser error stays the 500 of v3-common-011. A body that isn't valid UTF-8 is such an error (**KD-15**;
  Nightscout reads bad bytes as U+FFFD), a lone surrogate escape `"\ud800"` (**KD-12**) and a number beyond the double range
  such as `1e400` (**KD-16**; Nightscout reads it as ±Infinity) too.
- More than 1 048 576 JSON values in the body → **400** `{"status":400,"message":"request body has more than 1048576 JSON values"}`.
- A document deeper than 32 levels, or with more than 10 240 objects or 51 200 properties (Nightscout: 1024 levels,
  then its 500), → **400** `{"status":400,"message":"document nests deeper than 32 levels"}` (`document has more
  than 10240 objects`, `document has more than 51200 properties`); also for `settings` (**KD-14**).
- `extra` caps → **400** `{"status":400,"message":"unknown fields in loop exceed 131072 bytes"}`.
- A modelled field that can't be cast → **400** `{"status":400,"message":"bad value in field sgv: expected a number"}`
  (`bad value in the document: …` for an error at the document's root). These messages start lower-case, so
  they never equal the verbatim `Bad or missing …` texts clients compare (v3-common-032).
- **KD-10** keys that are canonical array indices keep their sent order; **KD-11** big and huge numbers in unknown
  fields keep their digits or take serde_json's spelling; **KD-13** malformed-JSON detail is t1scout's own (v3
  answers the plain 500 anyway).

## Output formats

| ID | Behaviour | Source |
|---|---|---|
| v3-common-020 | A path suffix is turned into an `Accept` header before routing: everything after the **first** `.` in the path is the extension (`/entries.json`, `/entries/{id}.csv`, `/entries/history/{ms}.xml`). An extension with no known MIME type → **406** `{"status":406,"message":"Unsupported output format requested"}`. An identifier containing `.` therefore cannot be addressed. | `shared/renderer.js:65-93`, `index.js:52`, `const.json:41` |
| v3-common-021 | Data responses (search, read, history) negotiate `json`, `csv`, `xml`. No `Accept` or `*/*` → JSON. Any other type (e.g. `.txt`, `Accept: text/plain`) → **406** as above. All other responses (writes, errors, `version`, `status`, `lastModified`) are always JSON. | `shared/renderer.js:101-109`, `shared/operationTools.js:10-26` |
| v3-common-022 | JSON data envelope: `{"status":200,"result":<document or array>}`. | `shared/renderer.js:117-122` |
| v3-common-023 | CSV: the raw document(s) with a header row, **no envelope**; a single document is one row. | `shared/renderer.js:130-138` |
| v3-common-024 | XML: root element `item`, XML declaration, **no envelope**; keys that are not valid XML names (`^[A-Za-z_][A-Za-z0-9._-]*$`) are written as `_encoded_<base64url of the key>` (with `_2`, `_3`… on collisions). | `shared/renderer.js:11-56,146-156` |

## Status codes and error bodies

| ID | Behaviour | Source |
|---|---|---|
| v3-common-030 | Status bodies are `{"status":<code>,"message":"<text>"}`; `description` and `warning` keys exist in the helper but no v3 route sets them. Some answers carry **no `message`**: `{"status":404}` (read/patch/delete of an unknown identifier), `{"status":410}`, `{"status":412}`, and the 200 bodies of PATCH and DELETE (`{"status":200}`). | `shared/operationTools.js:10-46` |
| v3-common-031 | An exception inside an operation (storage error, unexpected input) answers **500** `{"status":500,"message":"Database error"}` unless a response was already sent. | e.g. `generic/search/operation.js:66-70`, `const.json:44` |
| v3-common-032 | Messages are part of the contract: clients compare them word for word (AAPS matches `Bad or missing utcOffset field` and `cannot be modified by the client`, see the client survey in docs/api/clients/aaps.md). t1scout must return the strings below **verbatim**, with `{0}` replaced as shown. | `const.json:24-46` |

| Status | `message` | Raised by | Source |
|---|---|---|---|
| 400 | `Bad or missing Last-Modified header/parameter` | history | `const.json:25` |
| 400 | `Parameter limit out of tolerance` | search, history | `const.json:26` |
| 400 | `Bad or missing request body` | POST, PUT, PATCH | `const.json:27` |
| 400 | `Bad or missing identifier field` | POST, PUT (insert) | `const.json:28` |
| 400 | `Bad or missing date field` | POST, PUT, PATCH | `const.json:29` |
| 400 | `Bad or missing utcOffset field` | POST, PUT, PATCH | `const.json:30` |
| 400 | `Bad or missing app field` | POST, PUT, PATCH | `const.json:31` |
| 400 | `Parameter skip out of tolerance` | search | `const.json:32` |
| 400 | `Parameters sort and sort_desc cannot be combined` | search | `const.json:33` |
| 400 | `Unsupported filter operator <op>` | search | `const.json:34` |
| 400 | `Field <field> cannot be modified by the client` | POST (dedup), PUT, PATCH | `const.json:35` |
| 401 | `Bad access token or JWT` | all authenticated routes | `const.json:36` |
| 401 | `Missing or bad access token or JWT` | all authenticated routes | `const.json:37` |
| 403 | `Missing permission <permission>` | all collection routes | `const.json:38` |
| 404 | `Bad operation or collection` | unknown route | `const.json:40` |
| 406 | `Unsupported output format requested` | extension, negotiation | `const.json:41` |
| 422 | `Trying to modify read-only document` | PUT, PATCH, POST (dedup), DELETE | `const.json:42` |
| 500 | `Internal Server Error` | body parser | `const.json:43` |
| 500 | `Database error` | any operation | `const.json:44` |

`Not using SSL/TLS` (403) is defined but never sent by any route (`const.json:39`; no reference in `lib/`).

## Authentication and permissions

Credentials, JWT issuing and roles are specified in [auth.md](../auth.md) (issue #16). This section lists only
what is specific to v3. The request-auth extractor enforces v3-common-040…045.

| ID | Behaviour | Source |
|---|---|---|
| v3-common-040 | The only credential source is the `Authorization` header with exactly two space-separated parts, the first `bearer` in any case. The `token` query parameter is **not** read (search only ignores it as a filter). | `security.js:21-27`, `generic/search/input.js:110` |
| v3-common-041 | No usable header, including the literal `Bearer ` with an empty token → **401** `Missing or bad access token or JWT`. | `security.js:29-32` |
| v3-common-042 | The token is resolved without an `api_secret`, so it must be a JWT that verifies and names an existing subject. A raw access token, the API secret (plain or SHA-1), an invalid JWT, or a valid JWT whose subject was deleted → **401** `Bad access token or JWT`. | `security.js:34-38`, `lib/authorization/index.js:166-225,255-258` |
| v3-common-043 | A resolved token carries the subject's permissions **plus** the default role permissions. | `lib/authorization/index.js:261` |
| v3-common-044 | With `API3_SECURITY_ENABLE=false` every request (with or without header) has permission `*`. | `security.js:15-19` |
| v3-common-045 | A missing permission → **403** `Missing permission <permission>` naming the permission checked, e.g. `Missing permission api:treatments:update`. | `security.js:67-77`, `const.json:38` |
| v3-common-046 | Authentication runs after body parsing and the extension check, before any operation logic, so 401 precedes 400/404/410 of the operation. The order between 403 and the operation's own 400s differs per operation (see the table). | e.g. `generic/read/operation.js:63-66` |

| Operation | Permission checked | Order | Source |
|---|---|---|---|
| `GET /{col}` (search) | `api:{col}:read`; for `settings` **`api:settings:admin`** | 401 → 403 → 400 | `generic/search/operation.js:19-23` |
| `GET /{col}/history[/{ms}]` | `api:{col}:read`; for `settings` **`api:settings:admin`** | 401 → 403 → 400 | `generic/history/operation.js:127-131` |
| `GET /{col}/{identifier}` | `api:{col}:read` (also for `settings`) | 401 → 403 → 404/410 | `generic/read/operation.js:18` |
| `POST /{col}` | caller must hold `create` **or** `update`, else 403 naming `create`; then insert demands `api:{col}:create`, dedup replace demands `api:{col}:update` | 401 → 400 body → 403 → 400 validation | `generic/create/operation.js:21-33`, `generic/create/insert.js:20`, `generic/update/replace.js:24` |
| `PUT /{col}/{identifier}` | `create` or `update`, else 403 naming `update`; then insert → `create`, replace → `update` | 401 → 400 body → 403 → … | `generic/update/operation.js:19-30` |
| `PATCH /{col}/{identifier}` | `api:{col}:update` | 401 → 400 body → 403 → 404 | `generic/patch/operation.js:21-25` |
| `DELETE /{col}/{identifier}` | `api:{col}:delete` (soft and permanent) | 401 → 403 → 404 | `generic/delete/operation.js:16` |
| `GET /version` | none (no authentication) | | `specific/version.js:11-24` |
| `GET /status` | authenticated, no permission | 401 | `specific/status.js:56-59` |
| `GET /lastModified` | authenticated; each collection listed only with `api:{col}:read` | 401 | `specific/lastModified.js:49-55,86-89` |

## Document model

| ID | Behaviour | Source |
|---|---|---|
| v3-common-050 | `identifier` is the public key of a document. A stored document without one (written through v1) is presented with `identifier` = its `_id` as a string. `_id` is **never returned**. | `storage/mongoCollection/utils.js:10-16`, `storage/mongoCollection/find.js:17-23` |
| v3-common-051 | Addressing by `{identifier}` on **read and DELETE** (`findOne` → `filterForOne`) matches a document whose `identifier` equals it, or whose `_id` equals it: a 24-hex identifier matches the ObjectId and the string forms, any other string matches a string `_id` exactly, **whatever the stored identifier**. **PUT, PATCH and POST dedup** (`identifyingFilter`) match a document whose `identifier` equals it, or whose `identifier` does not exist and whose `_id` equals it (v3-doc-004(b)); a stored `identifier` of `""` or any other value is not matched by `_id`. When several match, sort `{identifier:-1, _id:-1}`: the largest stored identifier wins (byte order, absent/null last), then the larger `_id` (ObjectId before string). KD-61: a lowercase hex path finds and permanently deletes an identifier-less uppercase 24-hex **string** `_id`; Nightscout `idForms` answers 404 for that path. | `storage/mongoCollection/utils.js:105-124`, `storage/mongoCollection/utils.js:171-217`, `storage/mongoCollection/find.js:33-43`, `storage/mongoCollection/modify.js:38-44` |
| v3-common-052 | When a POST/PUT body has no truthy `identifier`, the server computes one: UUID v5 of `<device>_<date>`, plus `_<eventType>` when `eventType` is truthy, with namespace = the 16 ASCII bytes `NightscoutRocks!` (`4e696768-7473-636f-7574-526f636b7321`). `date` is the normalised epoch ms; a missing `device` is the text `undefined`, a `null` one the text `null`. The identifier is computed after the write purifier and date normalisation (v3-common-060), from the normalised `date`. A client-sent identifier is kept even when it differs from the computed one (only logged). | `shared/operationTools.js:6,97-126`, `generic/create/operation.js:35-37`, `generic/update/operation.js:32-34` |
| v3-common-053 | `srvModified` and `srvCreated` (epoch ms) are owned by the server. Every v3 write takes `srvModified` from one process-wide clock that never repeats or goes backwards (`max(now, last + 1)`), shared with the v1 and websocket writers. Insert: both = that value. Replace (PUT, dedup POST): new `srvModified`, `srvCreated` kept from the stored document (or = `srvModified` if it had none). PATCH and soft DELETE: new `srvModified` only. | `lib/server/srv-dates.js:23-31,53-58`, `generic/create/insert.js:25-29`, `generic/update/replace.js:29-33`, `generic/patch/operation.js:77-80`, `generic/delete/operation.js:81` |
| v3-common-054 | Search and read (not history) fill in a missing `srvModified` from the collection's fallback date (`entries`: `date`; `devicestatus`, `food`, `profile`, `treatments`: `created_at`; `settings`: none) and a missing `srvCreated` with that value. This happens in the response only. | `generic/collection.js:107-130`, `generic/setup.js:13-31,38-98`, `generic/search/operation.js:46`, `generic/read/operation.js:38` |
| v3-common-055 | Insert and replace set `subject` to the authenticated subject's name; PATCH and soft DELETE set `modifiedBy`. Without a subject (security off) neither is set. | `generic/create/insert.js:31-33`, `generic/update/replace.js:35-37`, `generic/patch/operation.js:82-84`, `generic/delete/operation.js:83-85` |
| v3-common-056 | `isValid: false` marks a soft-deleted document: excluded from search, **410** on read/PUT/PATCH, included in history. | `storage/mongoCollection/utils.js:93-95`, `generic/read/operation.js:33-35`, `generic/history/operation.js:23` |

### Date normalisation and validation

| ID | Behaviour | Source |
|---|---|---|
| v3-common-060 | POST and PUT (not PATCH) normalise dates before validation: the first parsable value of `date`, then `created_at` (only `date` when `API3_CREATED_AT_FALLBACK_ENABLED` is off) becomes `date` (epoch ms). `utcOffset` is set from it if the client sent none. `created_at` is **overwritten** with the UTC ISO form `YYYY-MM-DDTHH:mm:ss.SSSZ` in every collection, entries included (or deleted when the fallback is off). | `generic/collection.js:176-200` |
| v3-common-061 | Date parsing: a numeric string is a number; a number beyond ±8.64e15 (outside JavaScript `Date`) is unparsable; a fractional number is truncated to whole ms **before** the seconds rule (`1768464000.5` → `1768464000000`); a number below 946 684 800 000 (2000-01-01) is read as Unix **seconds**; still below → unparsable. Strings: ISO 8601 keeping its offset, else RFC 2822; before 2000 → unparsable. Falsy values (`0`, `""`) are unparsable. | `shared/dateTools.js:24-73`, `const.json:49`; moment 2.30.1 `create/from-string.js`, `create/from-anything.js`, `moment/moment.js:9-10` |
| v3-common-062 | `utcOffset` derived from an ISO string is that string's offset in minutes; derived from a number it is the server's local offset (moment local mode). | `generic/collection.js:187-189`, `shared/dateTools.js:43-59` |
| v3-common-063 | Validation, in this order, on POST, PUT and (only for fields present) PATCH: `date` must be a number **>** 946 684 800 000 → else 400 `Bad or missing date field`; `utcOffset` a number in −1440…1440 → else `Bad or missing utcOffset field`; `app` a string with a non-space character → else `Bad or missing app field`. POST and PUT-insert first check `identifier` is a non-blank string → else `Bad or missing identifier field`. | `shared/operationTools.js:56-89`, `generic/create/validate.js:15-24`, `const.json:49-51` |

Known differences (t1scout), each described in [ADR 0006 §8](../../adr/0006-storage-schema.md#8-known-differences-from-nightscout):

- **KD-4** a `date` or `created_at` value that is an array answers 400 (Nightscout uses the first parseable item).
- **KD-5** date forms moment reads that answer 400: ISO `T24:00:00`, week dates, ordinal dates, year-month, a space
  before `Z`, more than 9 fraction digits. An RFC 2822 string whose parsed civil year is below 1950 answers 400
  (3-digit `000`–`049`, 4-digit years below 1000, and 4-digit years 1000–1949 such as `15 Jan 1926`). 3-digit
  `126` is 2026 and is accepted. 2-digit years stay RFC 2822 (`26` → 2026, `99` → 1999). v3 still rejects a
  result before 2000 (v3-common-061).
- **KD-6** UTC offsets beyond ±24:00 or with minutes above 59 (ISO and RFC 2822) answer 400.
- **KD-7** ISO with lowercase `t`/`z`, and second `60` (read as 59), are accepted.
- **KD-8** instants outside −9999-01-02T01:59:59Z … 9999-12-30T22:00:00.999Z answer 400, including millisecond
  values just below 2000 (`946684799999` × 1 000).
- **KD-84** Last-Modified is omitted when the instant has a negative year or lies after 9999-12-30T22:00:00.999Z;
  Nightscout sends a `toUTCString()` that is not a valid HTTP date there.
- **KD-9** `utcOffset` with a fraction or outside i64 answers 400 (`utcOffset: 90.5` passes v3-common-063 in
  Nightscout).
- **KD-75** RFC 2822 strings that are not ISO 8601 are parsed with `jiff::fmt::rfc2822`, not moment. Accepted
  though moment rejects: any letter case on weekday, month, and zone names; second `60` (read as 59); military
  and unknown 3–5 letter zones as UTC; no space after the weekday comma; space before the comma; spaces around
  the time colons; nested trailing comments. Rejected though moment accepts: weekday without a comma; comments
  anywhere except one trailing comment after the zone; a second trailing comment; `GMT(comment)` with no space;
  inner U+00A0. Well-formed HTTP dates keep Nightscout's instant and offset.

The unit tests of the date casts pin these rows; compatibility cases for the ones that need a v3 POST (fractional
seconds, `946684800000`, `[T]`, a `null` device, `utcOffset: 90.5`) ship with the v3 write endpoints (#126).

### Side effects

| ID | Behaviour | Source |
|---|---|---|
| v3-common-070 | `API3_AUTOPRUNE_<COLLECTION>=<days>` (number > 0): after a successful write to that collection, at most once an hour, the server permanently deletes **in the background** every document with `srvCreated`, `created_at` or `date` older than the cutoff (any one suffices). | `generic/collection.js:137-169`, `storage/mongoCollection/modify.js:128-134` |
| v3-common-071 | Every successful write emits the storage-socket event (`create`, `update`, `delete`) and `data-received`, which refreshes the in-memory data used by v1 and the UI. Event payloads belong to the realtime spec. | `generic/create/insert.js:50-52`, `generic/update/replace.js:62-64`, `generic/patch/operation.js:96-100`, `generic/delete/operation.js:69-71,96-98` |

## Example (generated data): computed identifier

An entry posted without `identifier`, with `device: "synthetic-cgm"` and `date: 1768464000000`, gets the
identifier UUID v5(`NightscoutRocks!`, `synthetic-cgm_1768464000000`) =
`6b840500-97d0-5933-b68e-2d5eb0d244c3`. A treatment from `synthetic-pump` at the same time with
`eventType: "Meal Bolus"` gets `e674afa6-269e-50c3-ad8a-696143be12ed`. (Computed with an independent
UUID v5 implementation checked against the RFC 4122 test vector; to be confirmed by case v3-common-052.)

## Unknowns

- U-common-1: CSV column set when the documents in one answer have different keys or nested objects
  (decided by the `csv-stringify` dependency, not read).
- U-common-2: `utcOffset` derived from a numeric `date` depends on the server's time zone (v3-common-062). Which
  zone does the reference container run in (expected UTC → `0`)?
- U-common-3: **Resolved.** A JSON scalar or whitespace-only body → 500 (v3-common-011), an empty body → `{}` → 400
  (v3-common-012), a non-JSON `Content-Type` → 400 (v3-common-012). From body-parser 1.20.6 (the version 15.0.9
  locks) `lib/types/json.js:40,78-91`. Kept so the ID isn't reused.
