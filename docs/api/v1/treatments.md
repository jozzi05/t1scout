# API v1: treatments

Boluses, carbs, temp basals, notes, site changes, overrides and every other care-portal event. Shared rules are
in [query.md](query.md).

Citations: `path:line` at Nightscout **v15.0.9** (`c6a0d8e`). Router: `lib/api/treatments/index.js`
(below: `api/treatments`). Storage: `lib/server/treatments.js` (below: `server/treatments`).

## Endpoints

| Method | Path | Permission | Source |
|---|---|---|---|
| GET | `/api/v1/treatments` (`.json`; other suffixes also answer JSON) | `api:treatments:read` | `api/treatments:83-99` |
| POST | `/api/v1/treatments` | `api:treatments:read` + `api:treatments:create` | `api/treatments:146` |
| PUT | `/api/v1/treatments` | `api:treatments:read` + `api:treatments:update` | `api/treatments:194-206` |
| DELETE | `/api/v1/treatments` | `api:treatments:read` + `api:treatments:delete` | `api/treatments:191` |
| DELETE | `/api/v1/treatments/{id}` or `/*` | `api:treatments:read` + `api:treatments:delete` | `api/treatments:174-188` |

Write routes exist only when the API secret is set **and** the `careportal` feature is enabled (it is in the
default feature list; `DISABLE=careportal` removes the routes) (`api/treatments:209-211`, `lib/settings.js:182`).
Auth details: [auth.md](../auth.md).

## GET `/treatments`

| ID | Behaviour | Source |
|---|---|---|
| v1-treatments-001 | Default `count`: **100** without `find`, **1000** with any `find`. | `api/treatments:85-88` |
| v1-treatments-002 | Default order `created_at` descending; `sort[...]` is passed through. | `server/treatments:273-285` |
| v1-treatments-003 | Without a `created_at`/`dateString`/`_id` constraint, only `created_at >= <ISO now − 4 days>` is read (string comparison). | `server/treatments:292-310`, `lib/server/query.js:121-139` |
| v1-treatments-004 | In-memory shortcut: when the query string has no key other than `count` and the cache (last 60 hours) holds at least `count` treatments, the newest `count` cached treatments are returned. A `token`/`secret` query parameter disables the shortcut. | `api/treatments:90-98`, `lib/server/cache.js:27-31` |
| v1-treatments-005 | `find[eventType]`, `find[notes]`, `find[enteredBy]` accept `/pattern/flags` and become regular expressions; other values are exact strings. | `server/treatments:297-301`, `lib/server/query.js:446-452` |
| v1-treatments-006 | Typed fields: `absolute amount carbs date duration fat glucose insulin insulinNeedsScaleFactor programmed protein rate targetBottom targetTop unabsorbed percent` number-like, `absorptionTime endmills mills percentage pumpId timeshift utcOffset srvCreated srvModified` integer, `automatic isBasalInsulin isReadOnly isValid` boolean. `created_at`, `eventType`, `enteredBy` etc. are strings. | `lib/server/query-coercion.json` (`treatments`) |
| v1-treatments-007 | **Every returned treatment has `carbs` and `insulin`**: the API applies `Number()` to both, so a missing value becomes `NaN`, which JSON-encodes as **`null`**; a stored string `"20"` is returned as `20`. | `api/treatments:40-42` |
| v1-treatments-008 | `deNormalizeDates` on: `created_at` is re-expressed in the stored `utcOffset` (`…+02:00`) and `utcOffset` is removed. | `api/treatments:44-48` |
| v1-treatments-009 | `Last-Modified` = newest `created_at` (or `timestamp`) among results; `If-Modified-Since` not older → **304**. (KD-84) | `api/treatments:34-77` |
| v1-treatments-010 | Refused operator → 400 ([v1-query-042](query.md#find-filters)); other errors, including an unparsable date operand → **500** `{"status":500,"message":"Query Error","description":"<error message>"}`. | `api/treatments:28-32` |

t1scout notes on GET (ADR 0006 §8, KD-76): a `find` on an unmapped name answers 400. Extra-only query-coercion names that stay unmapped: `amount`, `programmed`, `unabsorbed`, `insulinNeedsScaleFactor`, `absorptionTime`, `percentage`, `timeshift`, `automatic`, `isBasalInsulin`, `mills`, `endmills`. `relative`, `preBolus`, `isAnnouncement`, `readOnly` and `readonly` compare typed; upstream leaves them strings (v1-treatments-006), so `find[relative]=5` matches a stored `5` here and matches nothing upstream.

More t1scout notes on GET:
- Every read is a database read; there is no in-memory shortcut (v1-treatments-004), so the answer always has the
  database field set. Test: `xdrip4ios_x7_no_suffix_no_find_answers_json_newest_first`.
- No `deNormalizeDates` (v1-treatments-008): it is a Nightscout setting that is off by default, and t1scout behaves as
  "off" (`created_at` in UTC with `Z`, `utcOffset` kept).
- Only `sort[created_at]` is accepted, with the MongoDB driver's directions; any other key answers 400. Ascending
  answers the oldest rows oldest first and selects at most 1 000 rows (KD-89, [query.md](query.md#sorting)). Tests:
  `sort_created_at_ascending_answers_oldest_first`, `sort_other_field_is_400`, `plan_read_ascending_is_one_page_at_most`.
- A storage failure before the first byte answers 500 `{"status":500,"message":"Query Error","description":"storage
  error"}` (v1-treatments-010's shape, fixed description). After the first byte the body is aborted, never completed
  as valid JSON. Tests: `list_storage_failure_before_first_byte_is_500_query_error`,
  `list_pool_failure_before_first_byte_is_500_query_error`, `treatments_read_aborts_after_first_byte_on_page_failure`.
- `find[isValid]` is mapped: reads hide soft-deleted treatments unless `find` names `isValid` (v1-query-090). Tests:
  `is_valid_false_lists_soft_deleted`, `is_valid_exists_lists_every_row`.
- `$not` answers 400 ([query.md](query.md#t1scout-query-language)), as in Nightscout. Test:
  `not_operator_is_400_like_nightscout`.
- A stored `null` `carbs` / `insulin` reads back as `null`. Nightscout applies `Number()` and answers `0` for a stored
  `null`; t1scout stores `null` and absent alike. Both mean "no carbs" to the surveyed clients. Tests:
  `stored_null_carbs_renders_null`, `carbs_and_insulin_are_null_when_absent`.

Tests: `crates/t1scout-nightscout/src/v1/treatments_tests.rs` (plan, order, paging, failures), the EXPLAIN tests
`explain_plan_read_*` in `crates/t1scout-nightscout/src/treatments/query_tests.rs`, and the router tests in
`crates/t1scout/src/v1_treatments_tests.rs`.

## POST `/treatments`

| ID | Behaviour | Source |
|---|---|---|
| v1-treatments-020 | Body: one object or an array. No size or shape check (unlike entries). t1scout caps a POST array at 10 000 posted documents: more → **400** `Too many treatments` (KD-29). | `api/treatments:103-108` |
| v1-treatments-021 | Missing `created_at` is set to now. A `created_at` moment cannot parse becomes now as well. t1scout: JS-falsy `created_at` (missing, `null`, `""`, `0`, `false`) becomes now; an unparsable value answers 400. | `api/treatments:113-115`, `server/treatments:499` |
| v1-treatments-022 | `created_at` is stored as UTC ISO with milliseconds (`2026-01-15T08:00:00.000Z`) and `utcOffset` (minutes) is set from the sent offset. | `server/treatments:496-509` |
| v1-treatments-023 | `eventTime`, if present, replaces `created_at` (via `new Date(eventTime).toISOString()`) and is removed. t1scout casts `eventTime` with the v1 `Instant` rules (KD-1, KD-2, KD-3). | `server/treatments:522-540` |
| v1-treatments-024 | Numeric coercion: `glucose targetTop targetBottom carbs insulin duration percent absolute relative preBolus` are converted with `Number()` (so `"20"` → 20). t1scout: `""` / `0` / `null` drop the drop-when-empty fields; a value `Real` cannot cast answers 400 (KD-71). Treatment `date` is cast with Instant to epoch ms (KD-33); `""` and JS-falsy numbers are stored as absent (KD-35); an unparsable value answers 400. Nightscout stores `date` as sent. | `server/treatments:511-520` |
| v1-treatments-025 | Removed when falsy (including **0**): `targetTop targetBottom carbs insulin percent relative notes preBolus`. Removed when `NaN`: `absolute duration` (so `absolute: 0` and `duration: 0` are kept, a missing `duration` is removed). `glucose` 0/NaN removes `glucose`, `glucoseType` and `units`. t1scout: dropped glucose does not 400 on unknown `units`; kept glucose with unknown `units` answers 400 (KD-53); `units: ""` pins the site unit and keeps `units` as `""` (KD-54), but until site units exist a kept glucose with `units` absent, `null` or `""` answers 400 (KD-92). `duration`/`absolute` `null` is absent; `""` and booleans answer 400 (KD-71). | `server/treatments:542-570` |
| v1-treatments-026 | `eventType: "Announcement"` adds `isAnnouncement: true`. | `server/treatments:535-537` |
| v1-treatments-027 | Dedup/upsert key, first that applies: (1) `identifier` (with `UUID_HANDLING` also matching a legacy `_id` equal to it); (2) `_id`; (3) `created_at` + `eventType` + each client id present among `syncIdentifier id uuid NSCLIENT_ID`; (4) with no client id: `created_at` + `eventType` + same `carbs` and `insulin` + no client id or `identifier` on the stored record. A preBolus companion matches `{created_at, eventType}` only. Documents are applied in request order; later documents see rows of this request in planned state. t1scout notes: KD-26 (`created_at` as an instant; amounts compared as numbers). | `server/treatments:411-434`, `lib/server/treatment-fallback-key.js:25-61` |
| v1-treatments-028 | A match is **replaced** (`replaceOne`): fields not re-sent are lost, except `srvCreated` and `identifier`, which are carried over. No match → insert. | `server/treatments:90-96,191`, `lib/server/srv-dates.js:82-97` |
| v1-treatments-029 | `_id`: 24-hex → ObjectId; any non-empty string that is not 24 hex characters → dropped, moved to `identifier` if `UUID_HANDLING` and no `identifier`; empty/non-string → dropped. When `identifier` is present any `_id` is dropped. t1scout: `UUID_HANDLING` is always on (KD-25). | `server/treatments:447-464,413-418` |
| v1-treatments-030 | `identifier` or `eventType` that is neither string nor null → **500** `Mongo Error`. | `server/treatments:21-28,37-43`, `api/treatments:136-139` |
| v1-treatments-031 | `preBolus` (minutes, non-zero) with `carbs`: the carbs move to a second treatment at `created_at + preBolus` with the same `eventType` (and `notes`); the response contains both, companion immediately after its parent. Upstream still creates the companion when the parent has no carbs and stores `carbs: ""`, with no `utcOffset` and no `isAnnouncement`. t1scout skips that empty-carbs companion (KD-31). The companion upserts on `{created_at, eventType}` only. A re-send with other amounts inserts a second parent (rule 4) and replaces the companion (recorded: v1-treatments-031-prebolus). A re-send with other minutes writes a companion at the new time and the old one stays, so the carbs count twice until it is deleted (recorded: v1-treatments-031-prebolus-changed-minutes). | `server/treatments:52-74,219-259,530-533` |
| v1-treatments-032 | Response **200**: JSON array of the stored documents in request order, each with normalised `created_at`, `utcOffset`, `srvModified`, `srvCreated`. `_id` is set for inserts, rule-2 and identifier documents only; a document replaced by the fallback rules without an identifier gets no `_id`. A single object body still yields an array. t1scout notes: KD-25, KD-26, KD-27, KD-28, KD-30, KD-31. | `api/treatments:135-143`, `server/treatments:122-163,196-209,268` |
| v1-treatments-033 | Database errors → **500** `{"status":500,"message":"Mongo Error","description":…}`. | `api/treatments:136-139` |
| v1-treatments-034 | `targetTop` / `targetBottom` are stored in mg/dL by convention, whatever the site units. Careportal converts mmol form values by 18.01559 before POST; Trio Temporary Target uploads send targets with no `units`. t1scout pins v1 targets to mg/dL and ignores document `units` and site units. | `client-core/careportal/normalize-treatment.js:66-69`, `client/renderer.js:217-220`, Trio `TempTargetsStorage.swift:310-327` @ `3491b2b` |
| v1-treatments-035 | Strings are HTML-sanitised before storage ([v1-query-102](query.md#write-payloads)). Notes emptied by sanitising are then dropped by the empty-notes rule; `<b>x</b>` is kept; 030 sees a purified `identifier`. Recorded case `v1-treatments-035-sanitise`. | `lib/api/treatments/index.js`, `lib/server/treatments.js:38-39` |

## PUT `/treatments`

| ID | Behaviour | Source |
|---|---|---|
| v1-treatments-040 | Body: one object. Same normalisation as POST (v1-treatments-022…026), then upsert by `identifier` > `_id` > `created_at`+`eventType`(+client ids, amounts included). PUT (`save`) calls `prepareData` but never `finishUpsert`, so a PUT with `preBolus` and carbs drops carbs from the parent and creates no companion. t1scout PUT keeps carbs on the parent and writes no companion (KD-72); sent after a POST that split the same meal, it leaves that companion, so the carbs count twice. PUT numeric `0` `created_at` becomes now; Nightscout stores 1970-01-01 (KD-73). Other falsy `created_at` values already become now upstream. A PUT array body is not rejected upstream (`save` validates no shape; `replaceOne` of an array fails as 500 `Mongo Error`); t1scout answers 400 (KD-74). | `server/treatments:332-345` |
| v1-treatments-041 | Response **200** with the saved object (not an array). | `api/treatments:197-204`, `server/treatments:376` |
| v1-treatments-042 | A PUT without `_id`/`identifier` that matches nothing inserts a new treatment. | `server/treatments:350` (`upsert: true`) |

t1scout notes on POST and PUT:
- The caller needs `treatments:create` (POST) or `treatments:update` (PUT) and `treatments:read`, checked before the
  body is read. Tests: `uploads_need_the_write_and_the_read_permission`,
  `anonymous_post_over_the_body_cap_is_401_not_413`.
- A request is stored as a whole or not at all: a refused document (400 or the 500 of v1-treatments-030) or a storage
  failure (500 `Mongo Error`, fixed description) stores nothing. Tests: `event_type_number_is_500_mongo_error`,
  `post_storage_failure_is_500_and_stores_nothing`.
- Each request that stores something writes one audit row with the number of stored rows; `[]` answers `[]` and writes
  none. Tests: `post_writes_one_write_audit_row`, `put_writes_one_write_audit_row`,
  `post_empty_array_answers_empty_array_without_audit`.
- Every recorded `v1-treatments-*` case without an intended difference is replayed in-process against its Nightscout
  recording: `matches_recorded_*` in `crates/t1scout-nightscout/src/v1/treatments_tests.rs`.

## DELETE

| ID | Behaviour | Source |
|---|---|---|
| v1-treatments-050 | `DELETE /treatments/{id}` sets `find[_id]={id}` (24-hex matches both forms; UUID matches `identifier` or `_id`). | `api/treatments:174-188`, `lib/server/query.js:146-161` |
| v1-treatments-051 | `DELETE /treatments/*` and `DELETE /treatments?find[...]` delete **everything** matching, within the default 4-day `created_at` window unless `find` constrains dates. `count` does not limit it (default 10 is set but unused). | `api/treatments:153-172,183-186,191`, `server/treatments:312-330` |
| v1-treatments-052 | Response `200 {"acknowledged":true,"deletedCount":N,"n":N}`; unknown id → `deletedCount: 0`. | `api/treatments:168` |

t1scout notes on DELETE:
- A bad `count` answers 400 on every DELETE, `/{id}` included ([v1-query-032](query.md#count)); a valid one never
  limits the delete. Tests: `delete_id_bad_count_is_400`, `delete_refused_operator_and_bad_count_are_400`.
- `/{id}` without a `find` deletes that id (24-hex in either case, UUID through `identifier` or `_id`, any other text as
  `_id`) in one transaction; an unknown id answers `deletedCount: 0` and writes no audit row. With a `find` the id is
  set as `find[_id]` and ANDed with the other keys, as Nightscout does. `/*` deletes what `find` matches, and a sent
  `find[_id]` is dropped there, as upstream drops the `*` it set as `_id`. Soft-deleted treatments are deleted too
  (v1-query-091). Tests: `loop_l5_delete_by_24_hex_id`, `loop_l5_delete_by_uuid_matches_identifier`,
  `unknown_id_is_deleted_count_0_without_audit`, `delete_id_without_find_uses_the_id_path`,
  `delete_id_with_other_find_keys_ands_them`, `trio_t7_delete_by_client_id`,
  `trio_t10_delete_by_created_at_and_event_type`, `delete_star_uses_the_query_find`, `delete_includes_soft_deleted`,
  `plan_delete_star_drops_a_sent_find_id`.
- A UUID id with a `find` is served from the `find`'s own index, not the id's: SQLite walks the rows the other keys
  select (for example every row of one `eventType`) and checks the id on each. A 24-hex id with a `find`, and any id
  without one, is a point lookup. No surveyed client sends a UUID id with a `find`. Test:
  `explain_plan_delete_uuid_id_with_event_type`.
- A storage failure answers 500 `Mongo Error` (v1-treatments-033's shape, fixed description). Each delete writes one
  audit row per committed 5 000-row chunk (one for the id path). Tests: `delete_storage_failure_is_500_mongo_error`,
  `delete_by_find_records_one_audit_row_per_chunk`.

## Examples (generated data)

```http
POST /api/v1/treatments HTTP/1.1
Content-Type: application/json

{"eventType":"Meal Bolus","created_at":"2026-01-15T10:00:00+02:00","carbs":"30","insulin":2.5,"enteredBy":"synthetic-tester","notes":""}
```

```json
[{"eventType":"Meal Bolus","created_at":"2026-01-15T08:00:00.000Z","carbs":30,"insulin":2.5,
  "enteredBy":"synthetic-tester","utcOffset":120,"srvModified":1768464001000,"srvCreated":1768464001000,
  "_id":"65a4f0000000000000000002"}]
```

```http
GET /api/v1/treatments.json?find[eventType]=Note&count=1
```

```json
[{"_id":"65a4f0000000000000000003","eventType":"Note","created_at":"2026-01-15T12:30:00.000Z",
  "notes":"synthetic note","utcOffset":0,"srvModified":1768480201000,"srvCreated":1768480201000,
  "carbs":null,"insulin":null}]
```

## Unknowns

- U-treatments-1: PUT with an array body is not guarded. Upstream `save` validates no shape and `replaceOne` of an array fails as 500 `Mongo Error`. t1scout answers 400 (KD-74).
- U-treatments-2: Field set of the in-memory answer (cache adds `mills`, possibly `endmills`/`duration` from
  `durationInMilliseconds`; `lib/data/ddata.js:29-60`) versus the database answer. Compare both paths. Closed for
  t1scout: it has no in-memory path, so only the database answer exists.
- U-treatments-3: A POST array containing a `preBolus` item and an item that fails: response body on partial
  failure (`server/treatments:60-73` collects errors as an array).
- U-treatments-4: `find[eventType]=a/b/c` is parsed as a regex with invalid flags; expected 500 (not verified).
