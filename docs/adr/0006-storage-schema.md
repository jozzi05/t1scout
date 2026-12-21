# ADR 0006: Storage schema and shared document model

- Status: proposed
- Date: 2026-12-21

## Context

[ADR 0001](0001-stack.md) chose SQLite (WAL mode) with `sqlx` behind a small repository layer. Nightscout stores
seven data collections (`entries`, `treatments`, `devicestatus`, `profile`, `food`, `activity`, `settings`) in
MongoDB. Clients depend on several MongoDB and Nightscout behaviours that a naive relational schema would break:

- **Arbitrary client fields:** uploaders and looping apps store custom and nested fields that must round-trip
  verbatim ([v3-doc-011](../api/v3/documents.md#insert), [mig-doc-001](../migration/documents.md#every-collection)).
- **Two `_id` forms:** Nightscout distinguishes a 12-byte BSON ObjectId from a 24-hex string `_id`, and queries
  match 24-hex ids across both forms ([v1-query-070](../api/v1/query.md#_id-in-filters),
  [v1-entries-054](../api/v1/entries.md), [v3-common-051](../api/v3/conventions.md#document-model),
  `lib/server/object-id-forms.js:57-113` at `c6a0d8e`).
- **Non-unique `identifier`:** MongoDB does not enforce uniqueness on `identifier`; v1 deduplication and imports
  can leave multiple documents sharing one `identifier`, resolved on read by
  [v3-common-051](../api/v3/conventions.md#document-model) order.
- **Loose typing:** v1 writes and imports may store string `date` values, non-whole float `srvModified`, or
  absent `srvCreated` ([mig-doc-002](../migration/documents.md#every-collection),
  [mig-doc-010](../migration/documents.md#per-collection-notes)).
- **Strictly monotonic `srvModified`:** v3 history paging (`srvModified > cursor`) relies on a single
  process-wide monotonic clock restored from the stored maximum on boot
  ([v3-common-053](../api/v3/conventions.md#document-model),
  [v3-history-011](../api/v3/history.md#get-colhistorylastmodified), `lib/server/srv-dates.js:23-58`).

This ADR defines the table layout shared by all collection repositories, the dynamic query rules, field
ownership, `_id` and clock semantics, and the shared Rust primitives in `crates/t1scout/src/document.rs`.
Collection tables and migrations are added in their own issues (M2-04…M2-10); this ADR ships no migration file.

## Decision

### 1. One `STRICT` table per collection

Each Nightscout collection gets its own SQLite `STRICT` table (`entries`, `treatments`, `devicestatus`,
`profile`, `food`, `activity`, `settings`) with a common core plus per-collection typed columns:

```sql
-- Common core repeated in every collection table:
rowid        INTEGER PRIMARY KEY,         -- internal SQLite key, never exposed
id           TEXT    NOT NULL,            -- 24 lower-case hex for ObjectId; verbatim text for String
id_kind      INTEGER NOT NULL,            -- 0 = ObjectId, 1 = String
identifier   TEXT,                        -- NULL when absent; plain (non-unique) index
srv_created  INTEGER,                     -- derived from doc.srvCreated (NULL when absent or non-integer)
srv_modified INTEGER,                     -- derived from doc.srvModified, rounded up (ceil) for floats (NULL when absent or non-numeric)
is_valid     INTEGER NOT NULL,            -- 0 only when doc.isValid is JSON false, else 1
doc          TEXT    NOT NULL CHECK (json_valid(doc)), -- whole document except _id

UNIQUE (id, id_kind),
CHECK (id_kind IN (0, 1)),
CHECK (id_kind = 1 OR (length(id) = 24 AND id = lower(id) AND id NOT GLOB '*[^0-9a-f]*'))
```

- **Two `_id` forms (`id`, `id_kind`):** `0` is an ObjectId stored as 24 lower-case hex characters; `1` is a
  string stored verbatim with its original case. `UNIQUE (id, id_kind)` allows an ObjectId and the same 24-hex
  text as a string to be distinct documents, matching Nightscout ([v1-entries-054](../api/v1/entries.md),
  [v3-doc-011](../api/v3/documents.md#insert), [mig-id-001](../migration/documents.md#identity)).
  Non-string, non-ObjectId `_id` values (numbers, objects, `null`) are not stored
  ([mig-id-003](../migration/documents.md#identity) skips and reports them). This answers **U-mig-6**.
- **`identifier` with a plain (non-unique) index:** Nightscout does not enforce uniqueness on `identifier` and
  v1 entry dedup can produce duplicates. All documents are stored; readers pick the winner in
  [v3-common-051](../api/v3/conventions.md#document-model) order (has `identifier`, then larger `_id`, ObjectId
  before string; `lib/api3/storage/mongoCollection/utils.js:105-124`, `lib/api3/storage/mongoCollection/find.js:33-43`).
  This answers **U-mig-7** ([mig-id-007](../migration/documents.md#identity)).
- **`doc` JSON payload:** holds the whole document **except `_id`**, as stored. Server dates (`srvCreated`,
  `srvModified`), `isValid`, `modifiedBy`, and `subject` remain inside `doc` when present and stay absent when
  absent ([mig-doc-002](../migration/documents.md#every-collection), [v1-entries-053](../api/v1/entries.md)).
- **Derived typed columns (Rust-filled):** every repository derives the nullable typed columns from `doc` in
  Rust and writes them in the same SQL statement as `doc`:
  - `srv_created`: `INTEGER`, filled only when `srvCreated` is an integer (or whole-number float within `±2^53`),
    else `NULL`.
  - `srv_modified`: `INTEGER`, filled when `srvModified` is a finite number fitting in `i64` after `ceil`. If
    `srvModified` is a non-whole float, the column holds `ceil(srvModified)` (rounded **up**) so strict
    `srv_modified > cursor` with an integer cursor is exact (`x > c ⇔ ceil(x) > c`,
    [v3-history-002](../api/v3/history.md#get-colhistory), [v3-history-011](../api/v3/history.md#get-colhistorylastmodified)).
    Non-numbers yield `NULL`.
  - `is_valid`: `INTEGER NOT NULL`, `0` **only** when `doc.isValid` is JSON `false`, else `1`
    ([v1-query-090](../api/v1/query.md#soft-deleted-records), `lib/server/soft-deleted.js:23-43`).
  - Per-collection query columns: e.g. `entries` (`date INTEGER`, `type TEXT`), `treatments` (`created_at TEXT`,
    `event_type TEXT`), `devicestatus` (`created_at TEXT`, `device TEXT`), `profile` (`start_date TEXT`,
    `created_at TEXT`), `food` (`created_at TEXT`), `activity` (`created_at TEXT`).
  - A typed column is filled only when the JSON value has the expected type; otherwise it is `NULL` and the
    document is still stored verbatim ([mig-rep-013](../migration/report.md#contents) reports unindexed values).

### 2. Dynamic queries (`find[...]`) without a typed column

Clients can filter on arbitrary nested fields such as `find[uploader.battery][$lt]=20`
([v1-query-040](../api/v1/query.md#find-filters), [v1-query-041](../api/v1/query.md#find-filters),
[v1-query-049](../api/v1/query.md#find-filters)).

- **Validated JSON path:** one function `json_path(field: &str) -> Result<String, DocumentError>`
  (`DocumentError::BadFieldPath`) splits `field` on `.`, rejects empty paths, empty segments, `"`, `\`, and
  control characters, and quotes every segment as `$."seg"` (e.g. `uploader.battery` → `$."uploader"."battery"`).
- **Bound parameter only:** the resulting path is always **bound as a SQL parameter** (`?1`), never formatted
  into SQL. A failing field name returns the resource's 400 error.
- **Type-guarded comparisons (MongoDB semantics, [v1-query-066](../api/v1/query.md#default-date-window-and-date-handling)):**
  SQLite's `json_extract` compares across SQLite affinities; to prevent cross-type matches:
  - `$eq`, `$gt`, `$gte`, `$lt`, `$lte`, `$in` are type-guarded:
    - Numeric operand: `json_type(doc, ?1) IN ('integer', 'real') AND json_extract(doc, ?1) <op> ?2`
    - String operand: `json_type(doc, ?1) = 'text' AND json_extract(doc, ?1) <op> ?2`
    - Boolean operand (`$eq`, `$ne`, `$in`, `$nin` only): `json_type(doc, ?1) = 'true'` or `= 'false'`, never a
      `json_extract` comparison (SQLite extracts JSON booleans as `1`/`0`, so JSON `0` would otherwise match `false`).
  - `$ne` and `$nin` use `COALESCE(..., 0)` under `NOT` so SQLite's three-valued logic does not drop rows when
    the field is missing (`json_type` is `NULL`):
    - `$ne`: `NOT COALESCE(json_type(doc, ?1) IN (...) AND json_extract(doc, ?1) = ?2, 0)`
    - `$nin`: `NOT COALESCE(json_type(doc, ?1) IN (...) AND json_extract(doc, ?1) IN (?2, ...), 0)`
    Both forms match missing fields and values of another type, as in MongoDB (e.g. `isValid: {$ne: false}` in
    [v1-query-090](../api/v1/query.md#soft-deleted-records)).
  - On typed columns, `$ne` compiles to `col IS NOT ?2` and `$nin` to `col IS NULL OR col NOT IN (?2, ...)` (`NULL`
    means absent or another type, and both match).
  - `$exists=true` uses `json_type(doc, ?1) IS NOT NULL` (a field holding JSON `null` has `json_type = 'null'`,
    which is `IS NOT NULL`, so it counts as present); `$exists=false` uses `json_type(doc, ?1) IS NULL`.
  - Tests for the SQL query builder and these predicates ship with the query-builder PR, not this ADR; they cover a
    boolean operand against JSON `0`/`1` and a missing field.
- **Allow-lists:** explicit field-name allow-lists remain for `sort[...]` fields and for mapping known fields to
  their indexed typed columns.

### 3. Field ownership

Who sets, preserves, or removes each system field across write paths (per the v1, v3, and migration specs):

| Field | v1 write | v3 insert (`POST` / `PUT` upsert) | v3 replace (`PUT` / dedup `POST`) | v3 `PATCH` | v3 `DELETE` (soft) | Import (first run / re-run) |
|---|---|---|---|---|---|---|
| `_id` | Client 24-hex or `{"$oid"}` → `ObjectId`; non-hex dropped (`v1-entries-054`); else generated `ObjectId` | Client `_id` kept as given (24-hex stays `Str`, `v3-doc-011`); else generated `ObjectId` | Kept from stored document (`v3-doc-022`) | Kept from stored document | Kept from stored document | Kept verbatim (`mig-id-001`; `settings` over API gets new `ObjectId`, `mig-id-004`) |
| `identifier` | Kept if sent; UUID `_id` ≤ 256 bytes copied when `UUID_HANDLING` on & empty (`v1-entries-054`) | Client value or computed UUID v5 (`v3-common-052`) | Replaced by posted / path `identifier` (`v3-doc-022`, `v3-doc-041`) | Immutable (`v3-doc-071`) | Kept | Kept verbatim when present; never computed when absent (`mig-id-005`) |
| `srvCreated` | Set to `srvModified` on insert; kept on update (`v1-query-103`) | Set to `srvModified` (`v3-common-053`) | Kept from stored doc, or set to `srvModified` if stored doc lacked it (`v3-common-053`) | Untouched (`set_server_dates(m, None)`) | Untouched (`set_server_dates(m, None)`) | First run & re-run: kept verbatim when present, absent stays absent (`mig-doc-002`, `mig-id-012`) |
| `srvModified` | Stamped from `SrvClock` (`v1-query-103`) | Stamped from `SrvClock` (`v3-common-053`) | Stamped from `SrvClock` (`v3-common-053`) | Stamped from `SrvClock` (`v3-common-053`) | Stamped from `SrvClock` (`v3-common-053`) | First run: verbatim (`mig-id-011`); re-run/sync: stamped from `SrvClock` (`mig-id-012`) |
| `isValid` | Kept if sent; re-posting a soft-deleted entry removes `isValid` unless sent (`v1-entries-053`) | Kept if sent (normally absent) | Not carried over from stored doc; re-posting restores (`v3-doc-022`) | Immutable (`v3-doc-071`) | Set to `false` (`v3-doc-061`) | Kept verbatim (`mig-doc-003`) |
| `subject` | Not set | Set to authenticated subject name when security is on (`v3-common-055`) | Set to authenticated subject name when security is on (`v3-common-055`) | Immutable (`v3-doc-071`) | Kept | Kept verbatim (`mig-doc-004`) |
| `modifiedBy` | Not set | Not set | Not set | Set to authenticated subject name when security is on (`v3-common-055`) | Set to authenticated subject name when security is on (`v3-common-055`) | Kept verbatim (`mig-doc-004`) |

`Document::set_server_dates(srv_modified, None)` leaves `srvCreated` untouched (absent stays absent). On a v3
replace, the caller passes `Some(stored_srv_created)` when present, or `Some(srv_modified)` when the stored
document had none (`v3-common-053`).

### 4. `_id` generation, lookup, and length cap

- **Server-generated `_id`:** 12-byte Nightscout-style ObjectId (4-byte big-endian Unix seconds, 5 random
  process bytes, 3-byte counter wrapping at `2^24`), generated by `ObjectIdGen` seeded from the OS CSPRNG via
  `getrandom`. Startup fails with a clear error if OS randomness is unavailable. Out-of-range wall-clock times
  clamp pre-epoch to `0` and saturate beyond `u32::MAX` seconds.
- **Form choice belongs to the caller:** v1 write paths parse a 24-hex string or `{"$oid": "..."}` as
  `DocId::ObjectId`; v3 write paths keep a client 24-hex string `_id` as `DocId::Str` (`v3-doc-011`).
- **Lookup forms:** indexed lookups on `(id, id_kind)` and `identifier` in the repositories reproduce
  [v1-query-070](../api/v1/query.md#_id-in-filters), [v1-query-071](../api/v1/query.md#_id-in-filters), and
  [v3-common-051](../api/v3/conventions.md#document-model).
- **256-byte cap and non-blank requirement:** `_id` and `identifier` values longer than 256 bytes, or empty /
  whitespace-only strings, are rejected (`DocumentError::IdTooLong`, `DocumentError::EmptyId`). Outcome per path:
  - **API v3:** 400 `Bad or missing identifier field` ([v3-common-063](../api/v3/conventions.md#date-normalisation-and-validation)).
  - **API v1:** a UUID `_id` exceeding the cap is not copied to `identifier` ([v1-entries-054](../api/v1/entries.md)).
  - **Migration:** the document is skipped and reported ([mig-rep-012](../migration/report.md#contents)).

### 5. Process-wide server clock

`SrvClock` is a single process-wide monotonic millisecond clock (`max(now, last + 1)`) shared by every writer
(v1, v3, websocket, and migration; `v3-common-053`, `lib/server/srv-dates.js:23-31,53-58`). At startup, the
server seeds it from `MAX(srv_modified)` across all collection tables (`mig-doc-007`,
`lib/server/srv-dates.js:35-58`), and migration calls `advance_to` after importing so subsequent writes always
sort strictly after imported documents. Like Nightscout's restore, a single imported far-future `srvModified`
(e.g. a seconds/microseconds mix-up in source data) pins every later write to that value `+ n` (and
`saturating_add` at `i64::MAX` would repeat values); migration reports `srvModified` values more than a day in
the future ([mig-rep-013](../migration/report.md#contents)).

### 6. Glucose units

Documents are stored **as sent**, with no unit conversion or magnitude guessing (no "below 30 means mmol/L"
heuristic). Treatments keep `glucose` and `units` as sent, and profiles keep `store` entries in their own
`units` ([mig-doc-030](../migration/documents.md#per-collection-notes)). Values t1scout computes and typed glucose
columns are in mg/dL; conversion to mmol/L happens only at the edges (API responses where specified, and the UI).

### 7. JSON representation and numbers

`Document` uses `serde_json` with `preserve_order` and `float_roundtrip` (not `arbitrary_precision`).
Whole-number floats within `±2^53` (including `-0.0`) are normalised to integers (`120.0` → `120`, `-0.0` → `0`,
matching Node/V8 serialisation). Fractional floats (`1.5`, `1.5e12 + 0.5`), floats outside `±2^53`, and `u64`
integers up to `u64::MAX` keep their exact values and round-trip without precision loss.

### 8. Known differences from Nightscout

1. **JSON nesting depth 128:** `serde_json` rejects JSON nested deeper than 128 levels (Nightscout's purifier
   allows depth 1024, `v1-query-102`).
2. **256-byte cap on `_id` and `identifier`:** Nightscout imposes no byte limit (`v3-common-063`, `v3-doc-011`,
   `mig-id-001`); t1scout caps them at 256 bytes and rejects empty/blank ids.
3. **Dotted paths do not traverse arrays:** SQLite `json_extract(doc, '$."a"."b"')` does not descend through
   intermediate JSON arrays the way MongoDB's dotted path queries do.
4. **Object key order:** integer-like keys (`"2"`, `"1"`) are kept in insertion order rather than reordered
   numerically as Node/V8 objects do.
5. **Integers beyond `±2^53`:** kept exactly as `i64`/`u64`, whereas Node/V8 rounds them to IEEE 754 `f64`.
6. **Float number spelling:** `serde_json` can spell value-equal floats differently from Node/V8 (e.g.
   `9007199254740994.0` and `1e20` where Node writes `9007199254740994` and `100000000000000000000`).
7. **Header-form v3 history with fractional `srvModified`:** rounding `srv_modified` up with `ceil` can
   re-deliver a document whose fractional `srvModified` lies in `(c - 1, c)` on an `If-Modified-Since` (`>=`
   whole-second) query (`v3-history-003`), never miss one; clients deduplicate by `identifier`.

## Alternatives considered

- **SQLite generated columns (`GENERATED ALWAYS AS (json_extract(...))`):** keeps derivation in DDL, but
  Nightscout's loose typing rules (string vs numeric dates, whole-float dates, `ceil` on float `srvModified`,
  `isValid === false` only) are awkward and error-prone in SQLite expressions. Rust-filled columns keep the
  rules in one unit-tested module (`crates/t1scout/src/document.rs`).
- **Single generic `documents` table:** simpler DDL, but per-collection indexes and sorts (`entries.date`,
  `treatments.created_at`, `treatments.event_type`, …) would either require partial indexes over a mixed table
  or sacrifice query plans.
- **Fully typed relational columns:** breaks arbitrary client fields that Nightscout uploaders and looping apps
  rely on round-tripping verbatim (`v3-doc-011`, `mig-doc-001`).
- **`bson` crate for `ObjectId`:** pulls a large dependency tree for a single 12-byte value type. A hand-rolled
  `ObjectId` + `ObjectIdGen` is ~60 lines with only `getrandom`.

## Consequences

- Every collection repository shares one tested document model (`crates/t1scout/src/document.rs`) with uniform
  `_id`, `identifier`, `srvModified`, `isValid`, and dynamic `find[...]` handling.
- Unknown fields and odd types from Nightscout clients and imports round-trip verbatim without losing indexed
  query performance on well-typed documents.
- Migration open questions **U-mig-6** and **U-mig-7** are resolved.
- Collection table migrations (M2-04…M2-10) and the query builder implement this schema incrementally without
  re-deciding storage semantics per collection.
