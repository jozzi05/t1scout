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

### t1scout notes on GET

GET is served behind `v1.devicestatus.read` ([legacy-flags.md](../legacy-flags.md)), with any suffix and a trailing
slash, and needs `api:devicestatus:read`; the caller is checked before the query string, so a missing credential
answers 401 before any 400.

- The answer is the stored document as sent (sanitised at write), with `_id`, `created_at` (normalised UTC ISO with
  milliseconds), `utcOffset`, `srvModified` and `srvCreated` from the stored row. A soft-deleted status answers
  `isValid: false`. Tests: `stored_overlays_id_created_at_offset_and_stamps`, `stored_keeps_predbgs_and_extended`,
  `stored_soft_deleted_has_is_valid_false`, `nightguard_n13_returns_pump_extended_from_original`.
- No in-memory shortcut (002): every read runs on the database, so the answer is what Nightscout's database path
  answers. No `deNormalizeDates` (005): t1scout behaves as that setting's default, off.
- Default 10 rows (001), newest `created_at` first, equal times by newest id; 4-day window unless `find` constrains
  `created_at` or `_id` (003). Tests: `plan_read_default_count_is_10`, `plan_read_adds_4_day_window`,
  `plan_read_find_id_has_no_window`, `list_is_newest_created_at_first_ties_by_id`,
  `xdrip4ios_x13_no_suffix_answers_json_default_10`.
- Only `sort[created_at]` is accepted, with the MongoDB driver's directions (`1`, `asc`, `ascending`, `-1`, `desc`,
  `descending`, any case); any other key, direction or a second key answers 400 ([query.md](query.md#sorting)). As there
  is no `Last-Modified` (007), an ascending read streams oldest first and is not capped (KD-89 is about entries only).
  Tests: `plan_read_sort_created_at_both_directions`, `plan_read_sort_other_field_is_400`,
  `plan_read_ascending_is_not_capped`, `sort_created_at_ascending_oldest_first`,
  `no_last_modified_header_and_if_modified_since_ignored`.
- `find` takes `created_at`, `_id`, `identifier`, `device`, `isValid`, `uploaderBattery`, `uploader`,
  `uploader.battery`, `pump`, `pump.reservoir`, `pump.battery.percent`, `openaps`, `openaps.iob.iob`, `loop`,
  `loop.enacted`, `loop.failureReason`, `loop.iob.iob` and `loop.cob.cob`, compared typed (004). Any other field, such
  as `isCharging` or `pump.clock`, answers 400 (KD-93). `$not` answers 400, as Nightscout (pebble watchfaces'
  `find[loop.failureReason][$not][$exists]=true` included). Default reads hide soft-deleted statuses; naming
  `find[isValid]` turns that off (v1-query-090). Tests: `typed_find_uploader_battery_integer`,
  `pebble_u3_or_exists_matches_either`, `find_is_charging_is_400`, `pebble_u6_loop_failure_reason_not_is_400`,
  `list_hides_soft_deleted_unless_is_valid_named`.
- A storage failure before the answer starts answers 500
  `{"status":500,"message":"Query Error","description":"storage error"}`, where Nightscout answers 500 `[]` (006,
  KD-93); no surveyed client reads that body. Tests: `list_storage_failure_before_first_byte_is_500_query_error`,
  `list_timeout_before_first_byte_is_500_query_error`.

**Large reads and operational limits.** A read is done in pages of 100 statuses on `(created_at, id)`: one stored
status may hold up to 512 KiB (KD-45), so a page holds at most about 50 MB of stored JSON, more while it is parsed and
written out (3–11 KB per status is typical). The first page is read before the answer starts; the others are streamed,
each on its own pooled connection, as for
entries ([entries.md](entries.md), "Large reads"). A request has 30 s: a month of statuses at a 5-minute cadence
(about 8 600) takes about 2.5 s, while a very large read (about 100 000 statuses of 10 KB) can reach the limit, and the
body is then cut off (an aborted transfer, logged with `collection=devicestatus`). `find[_id]=<UUID>` reads every
status (about 1.3 ms per 1 000 rows), as the identifier has no index until the v3 API adds one; a 24-hex `_id` uses its
index. Tests: `list_streams_several_pages_as_one_array`, `list_aborts_after_first_byte_on_page_failure`,
`list_aborts_at_deadline`, `reporter_r8_two_sided_count_100000_streams_all`, and the EXPLAIN tests `explain_*` in
`crates/t1scout-nightscout/src/v1/devicestatus_tests.rs`.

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

### t1scout notes on DELETE

Both DELETEs are served behind `v1.devicestatus.write` ([legacy-flags.md](../legacy-flags.md)) and need
`api:devicestatus:delete` and `api:devicestatus:read`; the caller is checked before the path and the query string, so
a missing credential answers 401 before any 400. Tests: `write_flag_off_deletes_answer_like_unknown`,
`delete_needs_delete_and_read_permission`, `delete_id_caller_check_runs_before_the_path`.

- Every DELETE is one filtered delete, in chunks of 5 000 statuses with one audit entry per chunk and none when
  nothing matched. `find` is parsed as for GET (same fields, `$not` and other refused operators answer 400), with
  the 4-day window unless `find` constrains `created_at` or `_id`; soft-deleted statuses are deleted too
  (v1-query-091). Tests: `delete_star_with_1970_deletes_all_and_writes_one_audit_row`, `delete_find_respects_window`,
  `delete_includes_soft_deleted`, `delete_refused_operator_is_400`, `explain_delete_reset_1970`.
- `count` does not limit a delete (041), but a bad `count` answers 400 on every DELETE (v1-query-032).
  Tests: `delete_count_does_not_limit`, `plan_delete_bad_count_is_400`.
- `DELETE /{id}` with a 24-hex id (either case) sets `find[_id]` to it, replacing a sent `find[_id]`, and ANDs the
  other `find` keys, as Nightscout does: `/{id}?find[device]=other` deletes nothing when the status has another
  device. An unknown id answers `deletedCount` 0. `/*` is the same as `DELETE ?find…`. Tests:
  `delete_id_hex_deletes_one`, `delete_id_uppercase_hex_deletes_one`, `delete_id_with_other_find_keys_ands_them`,
  `delete_id_unknown_is_deleted_count_0_without_audit`, `plan_delete_id_replaces_find_id`,
  `plan_delete_star_drops_find_id`, `explain_delete_id_without_find`.
- Any other id answers 400 `Invalid _id format` with the description `Must be 24-character hex string.`, without
  Nightscout's `Got: <id>` (040, KD-57). Test: `delete_id_not_hex_is_400_invalid_id_format`.
- A storage failure answers 500 `Mongo Error`, logged once. Test: `delete_storage_failure_is_500_mongo_error_logged_once`.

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

Top-level `token` and `secret` are dropped from the original document before it is stored and skipped when an
older row is read; nested keys of that name are kept (KD-97).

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
