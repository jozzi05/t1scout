# API v1: entries

CGM readings (`sgv`), meter readings (`mbg`) and calibrations (`cal`). Shared rules (count, `find`, date window,
errors, auth) are in [query.md](query.md); this file only adds what is specific to entries.

Citations: `path:line` at Nightscout **v15.0.9** (`c6a0d8e`). Router: `lib/api/entries/index.js` (below: `api/entries`).
Storage: `lib/server/entries.js` (below: `server/entries`).

## Endpoints

| Method | Path | Permission | Source |
|---|---|---|---|
| GET | `/api/v1/entries` (`.json` `.csv` `.tsv` `.txt`) | `api:entries:read` | `api/entries:429` |
| GET | `/api/v1/entries/current` | `api:entries:read` | `api/entries:374-384` |
| GET | `/api/v1/entries/{id}` (24-hex) | `api:entries:read` | `api/entries:397-412` |
| GET | `/api/v1/entries/{type}` (`sgv`, `mbg`, `cal`, any string) | `api:entries:read` | `api/entries:413-417` |
| POST | `/api/v1/entries` | `api:entries:read` + `api:entries:create` | `api/entries:864-868` |
| POST | `/api/v1/entries/preview` | `api:entries:read` + `api:entries:create` | `api/entries:849-853` |
| DELETE | `/api/v1/entries` | `api:entries:read` + `api:entries:delete` | `api/entries:896` |
| DELETE | `/api/v1/entries/{id}` / `/{type}` / `/*` | `api:entries:read` + `api:entries:delete` | `api/entries:876-893` |
| GET | `/api/v1/count/{storage}/where` | `api:entries:read` (+ `api:<storage>:read`) | `api/entries:828`, `786-796` |
| GET | `/api/v1/times/{prefix}/{regex}`, `/times/echo/…` | `api:entries:read` | `api/entries:805-826` |
| GET | `/api/v1/slice/{storage}/{field}/{type}/{prefix}/{regex}` | `api:entries:read` (+ storage read) | `api/entries:841` |
| GET | `/api/v1/echo/{storage}/{model}/{spec}` | `api:entries:read` | `api/entries:597-611` |

Permissions and credential handling: see [auth.md](../auth.md). There is no PUT for entries.

## Stored document

Fields written by the server on POST (`server/entries:117-163`). Everything else is stored as sent.

| Field | Type | Notes |
|---|---|---|
| `_id` | ObjectId, serialised as 24-hex string | Server-assigned unless the client sent 24-hex. |
| `type` | string | Client-sent; not required. Non-string, non-null → 500 (`server/entries:105-110`). |
| `date` | number (epoch ms) | Client-sent, **not normalised**: a string `date` is stored as a string. |
| `dateString` | string | If sent, rewritten to the UTC ISO form of itself (`…T08:00:00.000Z`) (`server/entries:130`). |
| `sysTime` | string | UTC ISO of `dateString`, else of `date`, else now (`server/entries:122-129`). |
| `utcOffset` | number (minutes) | Offset parsed from `dateString`; `0` when derived from `date` (`server/entries:128`). |
| `identifier` | string | Copied from a non-hex string `_id` when `UUID_HANDLING` is on (`server/entries:330-346`). |
| `srvModified` / `srvCreated` | number (epoch ms) | See [v1-query-103](query.md#write-payloads). |

## GET `/entries`, `/entries/{type}`

| ID | Behaviour | Source |
|---|---|---|
| v1-entries-001 | Default `count` is 10. | `api/entries:471-473`, `lib/constants.json:8` |
| v1-entries-002 | Without `find`, all types are returned (sgv, mbg, cal, …). `/entries/{type}` adds `find[type]={type}`; it overrides any `find[type]` in the query. | `api/entries:347-357,413-416` |
| v1-entries-003 | Results are always ordered newest first by `mills`, falling back to `date`, regardless of `sort`. | `api/entries:150-159` |
| v1-entries-004 | Without a constraint on `date`/`dateString`/`_id` the database path only sees the last 4 days (`date >= now − 345600000`, numeric). t1scout uses the same span as `Value::Instant`. Falsy top-level `find[date]` (`""`, `0`, unparsable) is dropped and the window is added. | `server/entries:250-262`, `lib/server/query.js:121-139` |
| v1-entries-005 | In-memory shortcut: if `find` contains no key other than `type` and the cache (last 2 days) holds at least `count` matching entries, the answer comes from the cache. Type matching there: `sgv` = has an `sgv` field, `mbg` = has an `mbg` field, `cal` = `type === "cal"`, anything else matches nothing. Each result gets `mills` (`mills \|\| date`). | `api/entries:475-515`, `lib/server/cache.js:27-31` |
| v1-entries-006 | `find[date]` values are numbers (`parseFloat`). An ISO string in `find[date]` is therefore read as its year (`2026-01-15…` → `2026`) and matches nearly everything; use epoch ms for `date` or ISO for `dateString`. | `lib/server/query-coercion.js:90-93`, `lib/server/query-coercion.json` (`entries.date: number`), `lib/server/query.js:95-98` |
| v1-entries-007 | `find[dateString]` is compared as a string; stored `dateString` is UTC `Z` form since the POST normalisation, so a bound like `2026-01-15T08:00:00.000Z` compares correctly, a bound with another offset does not. t1scout compares `dateString` as an Instant (see [query.md](query.md#t1scout-query-language)). | `server/entries:130`, `lib/server/query.js:121-133` |
| v1-entries-008 | `find[date][$gte]=<non-numeric>` (e.g. `abc`) → `NaN` → error in date normalisation → **500** `{"status":500,"message":"Mongo Error","description":…}`. t1scout answers **400** (see [query.md](query.md#t1scout-query-language)). | `lib/server/query.js:95-101`, `api/entries:140-146` |
| v1-entries-009 | Refused operators → **400** as in [v1-query-042](query.md#find-filters). | `api/entries:144` |
| v1-entries-010 | Typed fields for coercion: `date delta filtered mbg scale sgv slope trendRate unfiltered intercept` (number), `glucose noise rssi trend utcOffset srvCreated srvModified` (integer), `isCalibration isReadOnly isValid` (boolean). `direction`, `device`, `type`, `dateString`, `sysTime` stay strings. | `lib/server/query-coercion.json` (`entries`) |
| v1-entries-011 | Records without `type` get a `type` in the response only: `sgv` for `/entries/current`, `{type}` for `/entries/{type}`, the stored record's type for `/entries/{id}`, and the `find[type]` value for `/entries?find[type]=…`. Plain `/entries` leaves untyped records untyped. | `api/entries:65-76,134-138,376` |
| v1-entries-012 | Setting `deNormalizeDates` (`DE_NORMALIZE_DATES`): when on, each result with `dateString` and `utcOffset` gets `dateString` re-expressed in that offset (`…T10:00:00.000+02:00`) and `utcOffset` removed. Default off. | `api/entries:78-85`, `lib/settings.js:51` |
| v1-entries-013 | `obscureDeviceProvenance` setting: when set, every returned `device` is replaced by its value. | `lib/middleware/obscure-provenance.js:3-15`, `api/entries:429` |
| v1-entries-014 | `Last-Modified` = newest returned record's `mills`/`date` (HTTP date). `If-Modified-Since` not older than that → **304**. An earlier check against the newest cached sgv can also answer 304 before the query runs. (KD-84) | `api/entries:95-123,161-183` |
| v1-entries-015 | Empty result → `200 []` (JSON) or empty body (CSV/TSV/text). | `api/entries:185-186,241-243` |

### Formats

| ID | Behaviour | Source |
|---|---|---|
| v1-entries-020 | Content negotiation order: `text/plain`, `text/tab-separated-values`, `text/csv`, `application/json`, default JSON. With `Accept: */*` or no `Accept`, **`/api/v1/entries` answers tab-separated text**, not JSON. `.json` or `Accept: application/json` gives JSON. | `api/entries:219-253` (express `res.format` picks the first listed type for `*/*`) |
| v1-entries-021 | Text formats have **no header row** and exactly five columns: `dateString`, `date`, `sgv`, `direction`, `device`. Each value is `JSON.stringify`-ed (strings quoted, numbers bare); a missing value is empty; `null` becomes `""`. Rows are joined with `\r\n`, no trailing newline. `.txt` and `.tsv` use tab, `.csv` comma. | `api/entries:185-210,220-237` |
| v1-entries-022 | JSON returns full stored documents (all fields, `_id` as hex string). | `api/entries:238-244` |

## GET `/entries/current`

| ID | Behaviour | Source |
|---|---|---|
| v1-entries-030 | Returns an **array** with the single newest entry of **any type** (not only sgv), from the last 4 days; `[]` if none. Formats as above. | `api/entries:374-384`, `server/entries:26-48` |

## GET `/entries/{id}`

| ID | Behaviour | Source |
|---|---|---|
| v1-entries-040 | A 24-hex id (either case) returns `[entry]`, matching the id stored as ObjectId or string; no date window. | `api/entries:397-412`, `server/entries:236-242` |
| v1-entries-041 | Unknown id → `200 []`. Soft-deleted (`isValid:false`) → `[]`. | `api/entries:403-406`, `server/entries:240` |
| v1-entries-042 | A UUID or other non-hex string is treated as a **type**, so `/entries/<uuid>` returns `[]` (unless entries have that type). | `api/entries:413-416`, `lib/server/object-id-forms.js:40-44` |

## t1scout notes on reads

GET `/api/v1/entries`, `/entries/current`, `/entries/{id}` and `/entries/{type}` are served behind the
`v1.entries.read` flag ([legacy-flags.md](../legacy-flags.md)). HEAD answers the same headers without a body.

- The caller needs `api:entries:read`; the check runs before the query string is read, so a missing credential answers
  401 before any 400.
- `count`: default 10 (v1-entries-001); an explicit count above 100 000 is clamped (ADR 0006 §7); `count=0` with a
  two-sided date window reads up to 100 000. The legacy `count` rewrites answer `Deprecation: true` and a `Warning`
  header (v1-query-034, v1-query-035).
- `/entries/current` and `/entries/{id}` ignore the query string, as Nightscout does. `/entries/{id}` hides a
  soft-deleted entry (v1-entries-041).
- `sort[date]` follows [query.md](query.md#sorting). An ascending sort selects the **oldest** rows, at most 1 000
  (KD-89), and the answer is still newest first (v1-entries-003).
- `If-Modified-Since` is read as an RFC 2822 date (an HTTP date is one). Nightscout's `new Date()` also reads ISO
  strings; t1scout treats those, like any unparsable value, as absent and answers 200, the safe direction. The 304
  compare is the newest `date` in full milliseconds against the whole-second header, as upstream (`api/entries:173`).
  An empty result, or a newest `date` outside the HTTP-date range (KD-84), is never 304.
- No in-memory cache: every read runs on the database. Nightscout's cache shortcut (v1-entries-005) and its early 304
  from the newest cached sgv (v1-entries-014, second sentence) do not exist; the answer is what the database path of
  Nightscout answers.
- Default reads hide soft-deleted entries (v1-query-090). Top-level `find[isValid]` filters on whether the entry is
  live and turns off that hiding: `find[isValid]=false` lists soft-deleted entries, `find[isValid]=true` and
  `find[isValid][$ne]=false` list live ones, `find[isValid][$exists]=true` lists every row, and
  `find[isValid][$exists]=false` lists none ([query.md](query.md) K2). Nested `isValid` (inside `$and` / `$or`) does
  not switch visibility. Tests: `entries_hide_soft_deleted`, `entries_is_valid_false_lists_soft_deleted`,
  `entries_is_valid_true_lists_live_only`, `entries_is_valid_ne_false_lists_live_only`,
  `entries_is_valid_exists_lists_every_row`, `entries_is_valid_exists_false_lists_none`.
- Storage failures answer 500 `Mongo Error` with a fixed `description`, like POST.

**Large reads.** A read is done in pages of 1 000 rows on `(date, id)`, newest first. The first page is read before
the answer starts, so its errors are ordinary 400 or 500 answers and the 304 is decided on it. The other pages are
streamed (chunked body): each page takes a pooled connection and gives it back before the client reads, and no read
transaction spans pages. So a reading newer than the paging cursor never appears in the answer, a backfilled older one
may, and a row that exists for the whole read is neither dropped nor repeated (like a MongoDB cursor without snapshot).
A request has 30 s (ADR 0006 §7); each statement runs under the time left. A page failure or the deadline after the
first page ends the body with an error: the client sees an aborted transfer, never a complete-looking array. The server
logs that once (`warn` for the deadline, `error` for a failure), with the collection, rows sent and elapsed time, plus
the error variant and SQLite result code for a failure; never values.

Tests: `crates/t1scout-nightscout/src/v1/entries_list_tests.rs` (count, paging, 304, sort, streaming),
`crates/t1scout-nightscout/src/v1/stream_tests.rs` (JSON framing, failed-page log),
`crates/t1scout-nightscout/src/entries/render_tests.rs` (stored document), the EXPLAIN tests `explain_v1_*` in
`crates/t1scout-nightscout/src/entries/query_tests.rs`, and the router tests in `crates/t1scout/src/v1_entries_tests.rs`.

## POST `/entries`

| ID | Behaviour | Source |
|---|---|---|
| v1-entries-050 | Body: one object or an array (≤ 10 000). Shape errors → 400 per [v1-query-101](query.md#write-payloads). | `api/entries:282-290` |
| v1-entries-051 | A **single object without a `date` key** is accepted and silently not stored: `200 []`. Arrays are stored regardless. | `api/entries:294-299` |
| v1-entries-052 | Dedup key: `sysTime` + `type`, used when both are truthy (a non-empty `type`). An entry with the same instant and type **updates** the stored one with `$set` (fields not sent are kept, an explicit `null` clears); it keeps the stored `_id` (a sent `_id` is ignored). Otherwise the upsert is on `_id`: an untyped entry (no `type`, `null` or `""`) whose `_id` is stored updates that entry with `$set`, whatever its type, keeping its `_id`; an untyped entry without `_id`, or with a new one, is inserted. A typed entry whose key doesn't match but whose `_id` is stored fails (duplicate `_id`) → 500. The upserts apply in request order (`bulkWrite`, `ordered: true`): a later entry of the batch with the same key (or, untyped, the same `_id`) updates the entry an earlier one wrote; on an error the entries before the failing one stay stored. | `server/entries:132-163,198-199,301-319` |
| v1-entries-053 | Re-posting an entry that was soft-deleted (`isValid:false`) restores it (`$unset isValid`) unless `isValid` is sent. | `server/entries:150-155` |
| v1-entries-054 | `_id`: 24-hex → stored as ObjectId on insert; for an untyped entry the `_id` also selects the entry to update (052). Non-hex string (e.g. UUID) → dropped, copied to `identifier` when `UUID_HANDLING` is on and `identifier` is empty. `null`, `""`, numbers, other objects → dropped. Extended JSON `{"$oid": "<hex>"}` → that ObjectId. | `server/entries:330-346`, `lib/server/object-id-forms.js:57-69` |
| v1-entries-055 | Response: **200**, JSON array of the documents as stored, in request order, each with `_id` (the stored record's id when deduplicated), `sysTime`, `utcOffset`, normalised `dateString`, `srvModified`, and `srvCreated` for inserts. Always JSON, regardless of `Accept`. | `server/entries:194-233`, `api/entries:262-271` |
| v1-entries-056 | A non-string `type` → **500** `Mongo Error`. Database errors → 500 `Mongo Error`. | `server/entries:105-114`, `api/entries:264-267` |
| v1-entries-057 | Strings are HTML-sanitised before storage ([v1-query-102](query.md#write-payloads)). Recorded case `v1-entries-057-sanitise` (plain strings: `v1-entries-057-plain`). Known differences: KD-80 (`<img>` and non-breaking-space spelling), KD-81 (`<td>` outside a table is unwrapped) and KD-83 (markup budget, see `v1-query-102-markup-budget`). | `server/entries:104` |
| v1-entries-058 | `POST /entries/preview` runs the same validation and sanitising and echoes the payload without storing. | `api/entries:300-322,849-853` |

t1scout notes on POST (ADR 0006 §8):

- POST never reads the query string: `count` (v1-query-033) and `sort` are ignored. The answer is always JSON.
- A storage failure answers 500 `{"status":500,"message":"Mongo Error","description":"storage error"}`: the
  `description` is fixed text, never the database error (U-query-3). The log line names the error variant only.
- **KD-17** a batch is stored all or nothing: when one entry fails, none of the request is stored (500). Nightscout's
  ordered `bulkWrite` keeps the entries before the failing one.
- **KD-18** `sysTime` is compared as an instant, not as text (v1 always writes the normalised UTC form, so this differs
  only for imported entries with another spelling). With several stored entries of one key, the oldest is updated, and
  the answer carries that entry's `_id`; Nightscout may answer the `_id` of an entry it didn't update.
- **KD-19** `isValid: true` is not kept as a field (validity is the soft-delete state). A merged entry whose unknown
  fields exceed the `extra` caps (ADR 0006 §7) → 400; Nightscout has no cap. `date: null` (or no `date`) on a merge
  keeps the stored `date`.
- **KD-20** an array entry without `date` takes its `date` from `dateString`; Nightscout stores none. With neither →
  400 naming `date` (Nightscout stores `sysTime` = now).
- **KD-21** an ObjectId `_id` matches a stored 24-hex string `_id` in any case (one id, ADR 0006 §2): an untyped entry
  updates it, and a typed entry with a new key answers 500 (duplicate `_id`); Nightscout inserts a second document in
  both cases. Within one request, entries this request already wrote or updated win key matches over stored ones after
  an `_id` update changed their `type` or `sysTime`; a stored entry whose key such an update changed no longer matches
  its old key, so a later entry with that key is inserted even when another, newer stored entry has it.
- `type: ""` is untyped for dedup (always inserted, or updated by `_id`) but stored as sent: kind `other`, text `""`.

These notes apply once POST `/api/v1/entries` is served by t1scout:

- **KD-32** an unparsable `date` or `dateString` → 400 naming that field. Nightscout writes `sysTime` null. A truthy
  bad `dateString` does not fall back to `date`. v1-entries-051 still answers `200 []`.
- **KD-33** `date` is stored and answered as epoch ms (numbers, numeric strings, ISO, RFC 2822). Nightscout stores
  `date` as sent, including strings. A sent `mills` is stored and echoed; reads order by `date`. RFC 2822 parse
  follows KD-5 and KD-75.
- **KD-34** a non-string `type` → 400 naming `type` (v1-entries-056 is Nightscout's 500). In a batch the index of
  the first reported error can differ from Nightscout's, which type-checks every document before any date work.
- **KD-35** `date` / `dateString` `""` and JS-falsy numbers (`0`, `-0`, `0.0`) are treated as absent for `sysTime`
  and omitted. Nightscout echoes them as sent. `false` stays a 400 (KD-3).
- **KD-36** a numeric-string `dateString` is read as epoch ms. Nightscout `parseZone` rejects it.

## DELETE

| ID | Behaviour | Source |
|---|---|---|
| v1-entries-070 | `DELETE /entries/{24-hex}` deletes that record (both id forms), no date window. | `api/entries:876-884`, `server/entries:50-66,250-262` |
| v1-entries-071 | `DELETE /entries/{type}` deletes **all** entries of that type matching `find`, within the default 4-day window unless `find` sets a date; `DELETE /entries/*` drops the type constraint. `count` does not limit the deletion. | `api/entries:885-893,553-572`, `server/entries:54` (`deleteMany`) |
| v1-entries-072 | `DELETE /entries?find[...]` deletes everything matching (`type` is not forced). Soft-deleted records are included. | `api/entries:896,553-572` |
| v1-entries-073 | Response `200 {"acknowledged":true,"deletedCount":N,"n":N}`. Refused query → 400. | `api/entries:563-571`, `lib/api/shared/delete-status.js:3-18` |

t1scout notes on DELETE by `_id`: a 24-hex id in either case matches the stored ObjectId or string form (one id, ADR 0006 §2). The delete does not match by `identifier`, does not check read-only flags, and includes already soft-deleted rows. An unknown id still answers `deletedCount` 0.

t1scout notes on `DELETE /entries?find`: the caller needs `entries` delete **and** read (401 before any 400). `count` is
validated (`count=0` → 400, v1-query-032) but never limits the delete; `sort` is ignored. `DELETE /entries/{spec}`
(v1-entries-070, 071) is not served yet; it follows in its own change (#143). A delete runs in chunks of at most
5 000 rows, each its own transaction with one audit entry and one change-feed batch; when a later chunk fails the
committed ones stay deleted and the answer is 500 `Mongo Error` (Nightscout's `deleteMany` is not atomic either).
`DELETE /entries?find[isValid]=false` removes only the matching soft-deleted rows (v1-entries-072, v1-query-091).
Test: `delete_by_is_valid_false_removes_only_soft_deleted`.
Tests: `crates/t1scout-nightscout/src/v1/entries_tests.rs`, `crates/t1scout/src/v1_entries_tests.rs`.

## Auxiliary read endpoints

These are debugging/report helpers. Whether t1scout needs them depends on the client survey.

| ID | Behaviour | Source |
|---|---|---|
| v1-entries-080 | `GET /count/{storage}/where?find[...]` → `[{"_id":null,"count":N}]`, or `[]` when nothing matches. `storage` ∈ `entries treatments devicestatus` (anything else = entries); same filter and date window as a list. | `api/entries:529-546,786-796,828`, `lib/server/aggregate.js:27-55` |
| v1-entries-081 | Any `pipeline` parameter on `/count` → **400** `The pipeline parameter is not supported by the Nightscout API v1. …`. | `lib/server/aggregate.js:17-23,40` |
| v1-entries-082 | `GET /times/{prefix}/{regex}` and `/slice/{storage}/{field}/{type}/{prefix}/{regex}` expand bash-style brace patterns into regexes on `dateString` (or `{field}`); more than 2000 patterns → **400** `Pattern too broad`. | `api/entries:20,629-759,826,841` |
| v1-entries-083 | `GET /echo/{storage}/…` returns `{query, input, params, storage}`: the MongoDB filter that would be run. | `api/entries:437-456,611` |

## Examples (generated data)

```http
POST /api/v1/entries HTTP/1.1
Content-Type: application/json

[{"type":"sgv","sgv":123,"direction":"Flat","device":"synthetic-cgm","date":1768464000000,"dateString":"2026-01-15T10:00:00.000+02:00"}]
```

```json
[{"type":"sgv","sgv":123,"direction":"Flat","device":"synthetic-cgm","date":1768464000000,
  "dateString":"2026-01-15T08:00:00.000Z","sysTime":"2026-01-15T08:00:00.000Z","utcOffset":120,
  "srvModified":1768464001000,"srvCreated":1768464001000,"_id":"65a4f0000000000000000001"}]
```

```http
GET /api/v1/entries.csv?count=2&find[date][$gte]=1768463700000
```

```text
"2026-01-15T08:00:00.000Z",1768464000000,123,"Flat","synthetic-cgm"
"2026-01-15T07:55:00.000Z",1768463700000,118,"Flat","synthetic-cgm"
```

```http
DELETE /api/v1/entries/sgv?find[date][$lte]=1768463700000
```

```json
{"acknowledged":true,"deletedCount":1,"n":1}
```

## Unknowns

- U-entries-1: Exact field set of in-memory answers (v1-entries-005) versus database answers: the cache path adds
  `mills`; whether the dataloader adds more fields was not traced. Compare both paths against the pinned container.
- U-entries-2: Whether the cache holds non-sgv types (mbg, cal) in all configurations (dataloader query not fully traced).
- ~~U-entries-3~~ Settled by case `v1-entries-014-unparsable-if-modified-since`: an unparsable `If-Modified-Since`
  is ignored: `200` with the full result and `Last-Modified` set, no 304 (database path; recent data not checked).
- U-entries-4: The `.svg`/`.png` suffixes reach `res.format`'s default branch (JSON) — not verified. `.html` is settled
  by case `v1-entries-020-html-suffix`: it answers JSON (`application/json`), like `.json`.
