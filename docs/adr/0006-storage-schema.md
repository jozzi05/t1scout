# ADR 0006: Storage schema: typed tables, a core and a Nightscout layer

- Status: accepted (2026-12-22, PR #282)
- Date: 2026-12-22

## Context

[ADR 0001](0001-stack.md) put storage in SQLite behind a small repository layer. Backlog decision 1 (#122)
proposed typed columns plus the whole Nightscout document as JSON. That keeps every document byte for byte, but it
makes the JSON the real schema: every query would need a fallback into the document, types would stay as loose as
whatever a client once sent, and the Nightscout shape would leak into every part of t1scout.

t1scout must serve Nightscout's API v3 fully and the legacy v1/v2 surface behind flags
([ADR 0002](0002-api-compatibility-scope.md) and its amendment), keep documents round-tripping for migration
([docs/migration](../migration/README.md)), record an audit entry for every write
([ADR 0003](0003-auth-and-audit.md)), and still be able to drop the Nightscout APIs one day without touching its
own data model.

The maintainer decided on #125:

1. Proper tables with real column types and real indexes: one column per documented field, documented nested data
   in child tables.
2. Every value is cast to its column type before it is saved. Specs cover every cast rule and edge case.
3. One JSONB column (`extra`) holds only new or unsupported fields.
4. Nothing filters, sorts or indexes on `extra`. Filters are an allow-list of implemented columns; any other field
   answers 400. Adding a filter needs a column and tests first.
5. No custom implementations where a built-in or a widely used library exists.
6. t1scout's own services and query builders build every query. The Nightscout APIs are a translation layer from
   the old model to the new one, separated so that removing them is painless.

This ADR turns these into rules. The collection issues (#126–#132) own the full column list of each table, the
query builder issue (#134) the builder, the parser issues (#135, #136) the query parsers. Backlog decision 1 in
#122 is superseded.

Inputs: the API specs ([docs/api](../api/README.md), cited by behaviour ID such as `v1-query-102`), the client
surveys ([docs/api/clients](../api/clients/README.md)) and the migration spec
([docs/migration](../migration/README.md)). Nightscout source citations are `path:line` at the pinned reference,
v15.0.9.

## Decision

### 1. Layering

```
 nightscout::v3 (on by default)            nightscout::legacy (v1, v2, /pebble; flags, off by default)
        \  parse body/query → Nightscout DTO → core input/filter; Nightscout ids, dates, units, ns_* rows /
         \__________________________ crate t1scout-nightscout ______________________________________/
                                     | services only; its own SQL only on ns_* tables
  crate t1scout-core:  services → query builders → repositories (crate-private) → core tables
  crate t1scout (bin): configuration, router composition, Store, the one migrations/ directory
```

- **Three workspace crates.** `t1scout-core` holds domain types, services, query builders, repositories, the clock
  and the id source. `t1scout-nightscout` holds API v3, the legacy APIs, the translators between Nightscout
  documents and core types, and the `ns_*` tables. The binary `t1scout` composes them. The core never depends on the
  Nightscout crate. Cargo rejects cycles between normal dependencies; the `cargo deny` wrapper rule also catches
  dev-dependency edges back into the Nightscout crate. Crates only the Nightscout layer needs (`bson`, `serde_qs`,
  `ammonia`) are banned everywhere else the same way.
- **The Nightscout layer reaches core tables only through core services.** Repositories are private to the core.
  The Nightscout crate runs SQL only on its own `ns_*` tables; reads that need `ns_*` columns go through the core
  builder's extension point (§4), so the core never names an `ns_*` table.
- **v3 vs legacy.** API v3 is fully implemented, on by default and the only data API of a fresh install. Removing
  `legacy` is painless now; removing `v3` becomes painless once a native data API replaces it. There are **no
  native HTTP data routes** in this ADR or the collection issues. v3 routes are documented through the OpenAPI
  router ([openapi.md](../process/openapi.md)); legacy routes are plain routes.
- **One migration set.** One `migrations/` directory at the workspace root, embedded once by the binary (two
  migrators on one database fail on each other's versions). Test helpers embed the same directory. Nightscout
  migrations are named `<version>_ns_<collection>.sql`, so dropping the Nightscout layer later is one additive migration
  that drops the `ns_*` tables.
- **Transactions.** Core services work on the caller's `WriteTx` and never commit a transaction they didn't open.
  A Nightscout write opens one `WriteTx` (`BEGIN IMMEDIATE`) with the caller's actor and the store clock read
  **before** `BEGIN IMMEDIATE`, calls the core service (core row, clock tick), writes its `ns_*` rows and
  commits: all or nothing. `WriteTx::commit` derives one audit entry from the change events already recorded
  on that transaction, inserts it, then `COMMIT`s. After a successful commit, `WriteTx` sends one
  change-feed message for that transaction. A delete-by-filter commits chunks of at most
  `MAX_DELETE_ROWS` (5 000) matching rows; each chunk is its own `WriteTx` with one audit
  entry whose count is that chunk's deleted core rows. Partial progress is visible if a later chunk fails, as with
  MongoDB `deleteMany`.
- **Audit granularity:** one audit entry per write request, never one per document. The entry lists the
  affected core ids and `count` is core rows, not Nightscout documents (a v1 treatment with a preBolus
  companion counts 2). Worst case is a v1 treatments POST of 20 000 core rows (320 KB of ids). A
  delete-by-filter writes one audit entry per chunk with that chunk's count. The audit log's order is `id`
  (`INTEGER PRIMARY KEY`); `at` is the store clock read before `BEGIN IMMEDIATE`, so later readers page by
  `id` only. The change feed (#133) carries per-document events, delivered as one broadcast message per
  committed transaction (record order).
- **The change cursor and soft delete live in the core**, because sync, the change feed, realtime and migration
  re-runs need them, and v3 history must report deletions.

### 2. Tables

**Every table** is `STRICT`, with foreign keys on. Booleans are `INTEGER CHECK (x IN (0,1))`; enumerations are
`INTEGER` or `TEXT` with a `CHECK` of the allowed values. Instants are `INTEGER` epoch milliseconds UTC, plus
`utc_offset_min` (−1440…1440) where the client supplied an offset. Every column in a collection issue is specified
with its type, nullability, `CHECK` and the API fields it maps from.

#### Core columns (every core collection table)

| Column | Meaning | Nightscout field |
|---|---|---|
| `id` | UUID v7, 16-byte `BLOB` primary key | none (Nightscout ids live in `ns_*`) |
| `modified_at` | change cursor from the strictly increasing clock (§6); NULL only for imported documents that never had one (mig-doc-002, v3-history-004) | `srvModified` |
| `server_created_at` | the stamp of the creating write (equal to its `modified_at`); kept by later writes; NULL only for imported rows without one | `srvCreated` |
| `deleted_at` | the stamp of the first write that marks the row deleted (soft delete, or create/replace/patch as deleted); kept by later writes that leave it deleted; NULL on undelete | `isValid` = `deleted_at IS NULL` |

Every core table is indexed on `modified_at` and on its collection instant. Each index is created by the first
PR whose query uses it, with its `EXPLAIN QUERY PLAN` test (migrations are immutable). v3 `DELETE` soft-deletes; a
hard delete (v1 `DELETE`, v3 `permanent=true`) removes the row and cascades. Both are audited.

#### Core collection tables

Native column names, no Nightscout spelling. The key columns this ADR fixes; the collection issues add the rest.

| Table | Key columns | Indexes |
|---|---|---|
| `entries` (#126) | `measured_at` (`date`), `kind` (sgv, mbg, cal, other; NULL = untyped, v1-entries-011), `sgv_mgdl` and `mbg_mgdl` REAL (one column per documented field: a row can carry both after a `$set` merge, and `find[sgv]`/`find[mbg]` map one to one), `direction` (known spellings; anything else is `other` with the original text kept, never 400), `trend`, `noise`, raw values, `rssi`, `device` | `(measured_at, id)` (`entries_measured_at`); `(kind, measured_at, id)` (`entries_kind_measured_at`); `(modified_at, id)` (`entries_modified_at`). #126 creates these three indexes. |
| `treatments` (#127) | `occurred_at` (`created_at`), `utc_offset_min`, `event_type` (free text, may be missing, v1-treatments-030; ≤ 1 024), `insulin`, `carbs`, `fat`, `protein`, `duration_min`, `rate`, `percent`, `absolute`, `relative` (all REAL), `notes` (≤ 16 384), `author` (`enteredBy`, ≤ 1 024), `glucose` + `glucose_unit` + `glucose_source`, `target_top` / `target_bottom` + `target_unit`, `profile_name` (≤ 256) | `(event_type, occurred_at, id)`; `(occurred_at, id)` (`treatments_occurred_at`); `(modified_at, id)` (`treatments_modified_at`). The `modified_at` index also serves `MAX(modified_at)` for v3 lastModified (v3-history-022). `uuid` (xDrip+ X5) filters always run inside the 4-day created_at window (v1-treatments-003); `treatments_occurred_at` serves them, no client-uuid index. `id` (Trio T7) DELETE runs inside the 4-day `created_at` window (v1-treatments-051); `treatments_occurred_at` serves that statement; no `ns_treatments_client_id`. |
| `devicestatus` (#128) | `recorded_at` (`created_at`), `utc_offset_min`, `device` (≤ 1 024); child tables `devicestatus_uploader` (`battery` INTEGER), `devicestatus_pump` (`reservoir` REAL, `battery_percent` INTEGER, `clock_at` instant), `devicestatus_loop` (`iob` REAL, `cob` REAL, `enacted` INTEGER 0/1, `enacted_at` instant, `failure_reason` TEXT ≤ 16 384), `devicestatus_openaps` (`iob` REAL), each `STRICT, WITHOUT ROWID` with `parent_id` primary key, present exactly when that subtree object was stored. Predictions and `pump.extended` stay JSON only. The Nightscout row holds the full original document. Queries reach the child fields through fixed correlated predicates on the child primary key (§4; #145), with no schema change. | `(recorded_at, id)` (`devicestatus_recorded_at`), created by #428 for the chunked age delete |
| `profile` (#129) | `recorded_at`, `valid_from` (`startDate`), `default_store`, `units` (pinned, §5); child `profile_store` (name, position, units, `dia`, `carbs_hr`, `delay`, `timezone`); child `profile_schedule` (kind basal/carbratio/sens/target_low/target_high, position, seconds, value) | `(valid_from, id)`; `(recorded_at, id)`. #129 creates `profile_visible_valid_from` only (`valid_from`, `id` WHERE `deleted_at IS NULL`); `recorded_at` and `modified_at` arrive with the first query that uses them |
| `food` (#130) | `occurred_at` (`created_at`; always filled: from `date` when `created_at` is absent; a document with neither is skipped and reported on import, KD-78), `utc_offset_min`, `kind` (`type`), `name`, `category`, `subcategory`, `portion`, `unit`, `carbs`, `fat`, `protein`, `energy`, `gi`, `hidden`, `hide_after_use`, `position`. Nightscout `_id` and v3 dedup live on `ns_food`. Quickpick `foods` stays in `extra`. `food` is an FK parent (`ns_food`); its NOT NULL/CHECKs are final; later changes are nullable ADD COLUMNs. | PK; `(occurred_at, id)` (`food_occurred_at`) for the v3 fallback lookup |
| `activity` (#132) | `occurred_at` (`created_at`), `kind` (`type`, free text, ≤ 1 024), `bpm`, `steps`, `accuracy`, `heartrate` (all REAL), `author` (`enteredBy`, ≤ 1 024). POST-equivalent replace by core id (Nightscout `replaceOne` by `_id`). Default v1 read returns `isValid: false` (v1-activity-005). Core search supports `Live` and `All`. `deleted_at` stores `isValid: false`; no activity `soft_delete`. v1 hard DELETE by `_id` is `activity::delete`. #134 delete-by-filter remains the filter path if a later API needs it. Index `(occurred_at, id)` (`activity_occurred_at_id`). A `kind` filter with an `occurred_at` range searches that index and applies `kind` to the rows in range. A `kind`-only filter walks the index: about 75 ms per year of 1/min data. v1 reads join `ns_activity` by its primary key (`activity_id`) and filter `isValid` on the live expression `(deleted_at IS NULL)` (`IsLive`, #155); no schema change. | `(occurred_at, id)` (`activity_occurred_at_id`); PK autoindex |
| `app_settings` (#131) | core columns (`id`, `modified_at`, `server_created_at`, `deleted_at`); `app_key` TEXT NOT NULL, non-empty, ≤ 1 024 characters: a truthy stored `identifier`, else `_id` as string. The app-defined content lives in the Nightscout row's `extra` (settings are app-owned and unsanitised, v3-common-013; only `modified_at` is a date, v3-history-022). App-settings content is opaque app data the UI renders only as text, never HTML; errors never include identifiers or content. | none yet (`app_key` deferred until a query uses it) |

Every child row that stands for an array element has a `position`; child rows reference their parent with
`ON DELETE CASCADE`, and every child foreign key is indexed.

#### Core tables that are not collections

`roles`, `role_permissions`, `tokens` and `token_role_assignments` (#140) are core tables. They are not
Nightscout collections: no `modified_at` and no change clock; their Nightscout `_id` round-trips later
in `ns_tokens` / `ns_roles` (1:1 on the core id), not in a core column. Parent tables `tokens` and
`roles` are not rebuilt. Later work is additive: #146 stores secret tags in child table `token_secrets` and
revokes a token by deleting it (cascade; no `revoked_at`, ADR 0003 amendment 2026-12-31); `expires_at` (D1)
is a nullable `ADD COLUMN`; #167 adds `user_role_assignments`.

`audit_log` (#161) is a core table that is not a collection: `id INTEGER PRIMARY KEY`, no `modified_at`,
no clock tick, and no foreign key to `tokens` or `roles`. Insert-only (`BEFORE UPDATE` / `BEFORE DELETE`
triggers). Order is `id`.

#### Nightscout tables (`ns_*`)

One `ns_<table>` per core table, **1:1**, keyed by the core row's id with `ON DELETE CASCADE`. No polymorphic
tables. Each holds what only Nightscout needs:

- **Ids.** `ns_id` is the Nightscout `_id`: an ObjectId as lowercase hex (`id_kind = 0`), anything else as the
  string sent (`id_kind = 1`, including uppercase 24-hex strings, mig-id-001). A posted v1 profile `_id` that is
  24-hex of either case is stored as a lowercase ObjectId; import keeps `$oid` as ObjectId and a JSON string as
  text. A generated lookup key folds 24-hex
  ids to lowercase and is **unique**: an ObjectId and a 24-hex string with the same hex in any case are one id, as
  Nightscout matches them (v1-query-070, v3-common-051, mig-id-002), so a delete by id hits one row. Non-string ids
  are not stored (mig-id-003). This answers U-mig-6.
- **`ns_profile`** (#129) is 1:1 with `profile` (`ON DELETE CASCADE`). It holds `ns_id` / `id_kind` /
  `ns_id_match`, `identifier` (not unique; no identifier index in this slice), `subject`, `modifiedBy`, `app`, the
  read-only flags, `units_text` (`units` as sent; NULL = absent) and `extra`. Index: unique `ns_id_match` only.
- **`ns_profile_store`** (#129) is optional 1:1 with `profile_store` (`ON DELETE CASCADE`). It holds
  `units_text` (store `units` as sent; NULL = absent), `dia_text` / `carbs_hr_text` / `delay_text` (posted
  string when the value was not a JSON number) and `extra`. Rowid `STRICT` table: `extra` can be large. PK
  `(profile_id, position)` is the FK index. No extra indexes. A row is written only when at least one
  Nightscout column is non-NULL.
- **`ns_profile_schedule`** (#129) is optional 1:1 with `profile_schedule` (`ON DELETE CASCADE`). It holds
  `time_text` (posted `time` when it differs from canonical `HH:MM` of stored seconds), `value_text` /
  `time_as_seconds_text` (posted string when the value was not a JSON number) and `extra`. Rowid `STRICT`
  table. PK `(profile_id, store_position, kind, position)` is the FK index. No extra indexes.
- **`identifier` is not unique**: duplicates are possible through v1 (mig-id-007). **Read and DELETE** address by
  identifier with Nightscout `filterForOne`: `identifier` equals the path, or `_id` equals it in any form, whatever
  the stored identifier. **PUT, PATCH and POST dedup** use `identifyingFilter`: `identifier` equals the path, or
  `identifier` does not exist and `_id` equals it. When several match, sort `{identifier:-1, _id:-1}`: the largest
  stored identifier wins (byte order, absent/null last), then the larger `_id` (ObjectId before string). This
  answers U-mig-7. Index `ns_entries_identifier` (`WHERE identifier IS NOT NULL`) serves the entries lookup (#126.2). #126 also creates partial indexes `ns_entries_client_id` and `ns_entries_date_string`.
- **`ns_devicestatus`** (#128) is 1:1 with `devicestatus` (`ON DELETE CASCADE`). It holds `ns_id` / `id_kind` /
  `ns_id_match`, `identifier`, `subject`, `modifiedBy`, `app`, the read-only flags, top-level `uploaderBattery`,
  and `original` (JSONB, NOT NULL): the complete document after parse, caps and predBGs truncation. Companion
  `extra` rows are not created for this collection. Index: unique `ns_id_match` only. String leaves of
  `original` are sanitised at write by the shared markup step (§3 step 2, one budget per request), so no route
  serves unsanitised markup (#145).
- **`ns_app_settings`** (#131) is 1:1 with `app_settings` (`ON DELETE CASCADE`). It holds `ns_id` / `id_kind` /
  `ns_id_match`, `identifier` (NULL = absent and JSON `null`; `""` is stored as sent), `subject`, `modifiedBy`,
  `app`, the read-only flags and `extra`. Indexes: unique `ns_id_match`, and `identifier`. PUT lookup reads
  `extra -> '$.date'`, `'$.utcOffset'`, `'$.eventType'`, `'$.device'`, `'$.app'`, `'$.subject'` and
  `'$.modifiedBy'` for the immutable check; it does not load the whole `extra` document. When the `app` /
  `subject` / `modifiedBy` column is NULL, the matching `extra` path is the stored value (KD-63).
- **`ns_activity`** (#132) is 1:1 with `activity` (`ON DELETE CASCADE`). It holds `ns_id` / `id_kind` /
  `ns_id_match` and `extra`. Index: unique `ns_id_match` only. `identifier` round-trips in `extra`.
- **`ns_food`** (#130) is 1:1 with `food` (`ON DELETE CASCADE`). It holds `ns_id` / `id_kind` / `ns_id_match`,
  `identifier` (NULL = absent and JSON `null`; `""` is stored as sent: matched by read/`find_one`, not by
  identifying lookup or POST dedup (b)), `date` (`date_at`), `app`, `subject`, `modifiedBy`, the read-only
  flags and `extra`. Quickpick `foods` stays in `extra`. Indexes: unique `ns_id_match`, and partial
  `identifier` (`WHERE identifier IS NOT NULL`). Identifying lookup reads `extra` paths (`date`, `utcOffset`,
  `eventType`, `device`, and `app` / `subject` / `modifiedBy` when those columns are NULL); it does not load
  the whole `extra` document. The v3 fallback looks up core `occurred_at` through `food::find_occurred_at`
  (index `food_occurred_at`, a core migration that stays if the Nightscout layer is dropped).
  v3 search with no `sort` orders `identifier`, `created_at`, `date`, then `_id` as
  `(id_kind DESC, ns_id)` (strings before ObjectIds, then the stored `_id` text). NULLs first on
  `identifier`, `created_at`, `date`; a food with no Nightscout row (no `_id`) sorts after the
  others in its tie. Default `created_at` sort uses the stored instant (KD-79). No index serves
  that order. The v3 food HTTP issue (#149/#150) must update the "Known differences (t1scout)" section of `docs/api/v3/search.md` so the
  no-sort order exception for food is Nightscout's v3-search-031 order.
- **`ns_treatments`** (#127) identifying lookup and v3 POST dedup use the same identifier rule as food:
  `identifier` NULL = absent and JSON `null`; `""` is stored as sent and is matched by read/`get_by_identifier`,
  not by identifying lookup or POST dedup (b)/(c). Identifying lookup reads `extra` paths (`date`, `utcOffset`,
  `eventType`, `device`, and `app` / `subject` / `modifiedBy` when those columns are NULL); it does not load
  the whole `extra` document. The v3 fallback looks up core `occurred_at` + `event_type` through
  `treatments::find_keys` (index `treatments_event_type_occurred_at`).
- **Nightscout-only fields clients filter or deduplicate on** are typed, indexed columns: client ids (`uuid`, `id`,
  `syncIdentifier`, `NSCLIENT_ID`), pump ids, `profilePlugin`, `isAnnouncement`, the treatment `date`, the entry
  `dateString` instant and `sysTime`, the entry `type` as sent whenever one was sent (the dedup key, also for
  `sgv`/`mbg`/`cal`; the core `kind` is derived from it by one function), top-level `uploaderBattery`, and every
  deduplication key (v1-entries-052, v1-treatments-027, v3-doc-004). Dedup keys made of core fields are looked up
  through the core service. Treatment `ns_treatments.client_ids_numeric` records which of the four client ids were
  stored as JSON numbers (import); a set bit with a NULL id column is rejected by CHECK. Each lookup has an
  `EXPLAIN QUERY PLAN` test. Plus `subject`, `modifiedBy`, `app` and the read-only flags.
- **Companion rows at every modelled level.** Each modelled object level that can carry unknown keys (a profile
  store, a schedule item) has an optional companion `ns_*` row with its own `extra`. Devicestatus does not get
  per-subtree companions; the recorded full-document copy stores the complete document on `ns_devicestatus.original`.
  Unmodelled subtrees of other collections still go into the nearest modelled level's `extra`. Profile store
  and schedule item companions exist (`ns_profile_store`, `ns_profile_schedule`). No backfill: no production
  writer of `ns_profile` exists yet. A future core path that replaces stores would cascade these companions
  away, so store replacement must go through the Nightscout layer.
- **`extra`** is a JSONB column (`jsonb()`, written from text, read back as text with `json()`) holding only fields
  t1scout doesn't model. It is never in a `WHERE`, `ORDER BY` or index. Round-trips compare JSON values; key order
  is not significant (mig-doc-001).

### 3. Write pipeline

Every Nightscout write, v1 and v3, goes through the same steps:

1. **Parse** the body into a JSON value (the last duplicate key wins and keeps the first key's position, as
   `JSON.parse`; v3 needs the value for its `{}`/array checks, v3-common-012), with body-parser's strict rules: one
   leading BOM is ignored, an empty body is `{}`, and the first non-whitespace character must be `{` or `[`. The
   size caps (§7) apply here: the body size, the JSON values per body, and the document depth while parsing; the
   object and property caps per document right after.
2. **Sanitise** string leaves (v1-query-102, v3-common-013; `settings` documents are exempt). The condition is
   Nightscout's own (`lib/server/purifier.js:49,85-104`): a string is passed to the sanitiser **only if it matches
   `/<[!/?A-Za-z]/`** (a `<` followed by an ASCII letter, `!`, `/` or `?`), and the sanitised result is kept only
   if its HTML-decoded text differs from the decoded input; otherwise the original string is kept. Every other
   string stays byte for byte, so `Pizza & beer`, `5 < 7` and `<3` are unchanged. Disallowed tags are discarded
   and their text is kept. Content of `script`, `style`, `textarea`, `option` and `xmp` is dropped. Comments are
   dropped. The sanitiser (`ammonia`) is configured to sanitize-html 2.17.5's default allow-list plus `img`.
   Expected outputs come from compatibility cases; any difference is a known difference (§8).
3. **Normalise** as Nightscout does per endpoint (table below).
4. **Validate** v3 input in the spec's order with its verbatim messages (v3-common-032, v3-common-063).
5. **Deserialise** into the Nightscout DTO, with unknown keys collected into `extra` at each modelled level; the
   error names the field path.
6. **Map errors** in one place per API (v1 and v3 formats). Messages name the field and the reason, never the value.
7. **Convert** into the core input type (units, ids, enumerations); the core service checks domain rules and writes.

Nightscout normalisation rules (each has a test in the issue that owns its collection):

| Rule | Source | t1scout |
|---|---|---|
| Treatment `carbs`, `insulin`, `targetTop`, `targetBottom`, `percent`, `relative`, `notes`, `preBolus`: `""`, `0`, `null` remove the field; an uncastable value follows KD-71 | v1-treatments-024/025 | drop empty; uncastable → 400 (KD-71) |
| `absolute`, `duration`: removed only when NaN; `0` kept. t1scout: `null` is absent; `""` and booleans answer 400 (KD-71) | v1-treatments-025 | KD-71 |
| `glucose` 0 or NaN removes `glucose`, `glucoseType` and `units`. An uncastable `glucose` follows KD-71 | v1-treatments-025 | drop 0/NaN; uncastable → 400 (KD-71) |
| `eventTime` replaces `created_at` and is removed. t1scout casts with Instant (KD-1, KD-2, KD-3); an unparsable value answers 400 | v1-treatments-023 | KD-1/2/3; unparsable → 400 |
| `Announcement` adds `isAnnouncement: true` | v1-treatments-026 | same |
| v1 `created_at` missing → now | v1-treatments-021, v1-devicestatus-022 | same |
| v1 `created_at` unparsable → now | v1-treatments-021, v1-devicestatus-022 | **400** (known difference) |
| ISO date without offset | read as UTC in the reference container | read as UTC |
| Fractional epoch milliseconds (Loop sends a Double) | — | truncated to whole ms, never rejected or rounded |
| v3 numbers below 946 684 800 000 are Unix seconds; still below → unparsable | v3-common-061 | same |
| `+` in query offsets decoded as a space | v1-query-063 | repaired before parsing |
| v1 single entry without `date` → `200 []` | v1-entries-051 | same |
| Entry `dateString` → UTC ISO; `sysTime`, `utcOffset` derived | v1 entries | same; stored as instants |
| devicestatus `predBGs` truncated to 288 | v1-devicestatus-023 | same |

### 4. Queries

- **Allow-list.** Each collection has a closed set of filterable fields mapped to columns. Values are typed and
  cast with the §5 rules. An unknown field, an unknown operator, a key that only exists in `extra`, or a hostile
  name (`$where`, `a;DROP`, `json_extract(...)`) answers **400** with the API's error body (v1-query-042 format;
  v3's spec'd message). Every filter, sort and projection the surveyed clients send
  ([clients](../api/clients/README.md)) maps to a column; the coverage table lives in #134 and the parser issues.
- **Core builds the SQL.** A filter is a tree of comparisons, `IN`, exists, regex, `AND`, `OR` and `NOT` over the
  collection's field enum. SQL is built with `sqlx::QueryBuilder`: **values are always bound; only string literals
  and `Column` names (an enum whose names are `'static` strings) are ever pushed as SQL text.** Fields of child
  tables are rendered as fixed `EXISTS (…)` predicates, so a negated condition on a child field also matches
  documents without that child, as in MongoDB. v1 follows Nightscout and refuses `$not` with 400 (v1-query-042);
  richer operators are left for t1scout's own future API. Client-driven query statements are not cached
  (`.persistent(false)`). Each statement runs under a progress-handler deadline, and the pool's
  `after_release` removes that handler so a dropped future cannot leave it on a reused connection.
  Sort indexes end in `id`.
- **Extension for Nightscout columns.** The Nightscout crate adds its columns to core queries through one
  extension per collection: a fixed `LEFT JOIN` of the 1:1 `ns_*` table, its prefixed `SELECT` columns, its field
  enum and its row type. The core's search, count and delete-by-filter are generic over the extension; the core
  alone uses an empty one. Children and companions are loaded once per page with a single bound list of the page's
  ids (`json_each`), never one query per row.
- **Delete-by-filter** (v1 `DELETE`, used by Trio and xDrip4iOS) deletes matching core rows in chunks of at most
  `MAX_DELETE_ROWS` (5 000). Each chunk runs inside its own caller `BEGIN IMMEDIATE` transaction, cascades to
  `ns_*` and child rows, and writes one audit entry with that chunk's count. A full delete of a large match set
  is not atomic: committed chunks stay deleted if a later chunk fails, matching MongoDB `deleteMany` partial
  progress.
- **Regular expressions** use SQLite `REGEXP` backed by the `regex` crate (linear time). The parser compiles every
  pattern in Rust **before** any SQL runs: invalid or JavaScript-only syntax (lookaround, backreferences) answers
  400 with the spec'd body. `/pattern/i` becomes `(?i)`; other flags answer 400.
- **Sorting** uses the requested key, or the v1 collection's default sort (v3 has none), with NULLs first when
  ascending, as in MongoDB. Ties are broken by the unique core row `id` in the same direction, which keeps common
  reads such as `sort$desc=date&limit=1` on one index. Nightscout v3 appends `identifier, created_at, date, _id`
  instead (v3-search-031); see §8.
- **Large v1 reads** (`count` up to the §7 clamp, possibly anonymous) are read in **keyset pages** of at most 1 000
  rows. The key is the full sort tuple **ending in the unique core `id`**, compared with NULL-aware predicates that
  follow the sort's NULL order, so ties and NULLs never drop or repeat a row. The first page is read before the
  response starts, so a timeout or error there is a normal error response. Each later page is read on a pooled
  connection that is **released before the page is written to the client**, and the body is a streamed JSON array
  under a per-request deadline. If a page fails or the deadline passes **after the first byte**, the response is
  aborted: the closing `]` is never written, so a client never receives a valid but incomplete array.
- **Projection** (`fields=`) is applied to the output document (v3-search-052).
- **Not adopted:** `sea-query`. Its SQLx binding pulls in SQLite extension loading; `QueryBuilder` is enough until
  joins or subqueries outgrow it.

### 5. Casting and units

Every value is cast to its column type before saving. A rejected value is a **400** over the API and a skipped,
reported document in migration ([documents.md](../migration/documents.md)). **The expected result of every cast
rule comes from Nightscout's behaviour** (JavaScript `Number()` or moment for coerced fields, the spec IDs), never
from what a library happens to do; where a library differs, the adapter is adjusted or the difference is listed in
§8.

**RFC 2822 exception (#398).** Instant strings that are not ISO 8601 are parsed with
`jiff::fmt::rfc2822`. Leading and trailing JavaScript whitespace is stripped first. A parsed
civil year below 1950 answers 400 (KD-5). Well-formed HTTP dates (`Thu, 15 Jan 2026 08:00:00 GMT`,
numeric `±HHMM`, `UT`/`GMT`/`Z`, and the obsolete North-American zones) produce the same instant
and offset as Nightscout. Where the parse and moment 2.30.1 disagree on malformed or obsolete
forms, t1scout follows the parse. Those disagreements are KD-5 (RFC 2822 years below 1950) and
KD-75.

| Kind | Accepts | Rejects |
|---|---|---|
| Real | JSON number; numeric string as `Number()` reads it (`"120"`, `" 12 "`, `"1e2"`, `"+0120"`) | `""` (where §3 doesn't drop it), whitespace only, `"NaN"`, `"Infinity"`, NaN/±∞, hex/binary/octal strings, booleans, arrays, objects |
| Integer | integer, whole float (`120.0`), numeric string of a whole number | a fraction, out of range, non-numeric |
| Instant | epoch ms as number or numeric string (fraction truncated); ISO 8601 (`Z`, `+02:00`, `+0200`, space separator; µs truncated to ms); ISO without offset as UTC; RFC 2822 (v3-common-061) | unparsable; in v3 also before 2000 |
| Boolean | `true`/`false`; `"true"`/`"false"` only where Nightscout coerces (v1-query-044) | anything else |
| Enumeration | known spellings | unknown: kept as text where Nightscout allows free text (entry `type`), else rejected |
| Text | a string within the column's length cap | over the cap; numbers in text fields per collection (default: rejected) |
| `null` | stored as absent | — |

Fields Nightscout types as numbers (`sgv`, `mbg`, `carbs`, `insulin`, `duration`, `rate`, `percent`, `absolute`,
targets, raw values) are REAL; INTEGER only where Nightscout says integer. **A health value is never rounded.**

**Units:**

- Entries are always mg/dL (Nightscout entries are mg/dL; backlog decision 2).
- Every surface that converts between mg/dL and mmol/L uses Nightscout's factor **18.01559**
  (`MMOL_TO_MGDL`, Nightscout `lib/constants.json:10`). The core type names it `MGDL_PER_MMOL`; the web
  formatter names it `MMOL_TO_MGDL`. Conversion stays unrounded in storage; a surface that displays or emits
  a converted value applies Nightscout's rounding after this conversion. A later Rust surface that ports
  Nightscout `Math.round` uses `let f = x.floor(); if x - f >= 0.5 { f + 1.0 } else { f }`
  (gives `Math.round`'s result for every finite x), or cites a compat case. `Math.round` rounds half toward +∞; `f64::round` rounds
  half away from zero; they differ for negative halves. This is the unit-handling record.
- Treatment `glucose`, and profile `sens`, `target_low`, `target_high` are stored **in the unit they were sent
  in**, with the unit beside them. v1/v3 document echo returns the stored value unconverted. A surface that
  converts does so through one glucose type with factor 18.01559.
  Converting on write would change values: `(x·18.01559)/18.01559 ≠ x` in floating point for thousands of
  three-decimal values. `basal` (U/h) and `carbratio` (g/U) are never converted. This matches mig-doc-030.
- The finite-value guard multiplies by `MGDL_PER_MMOL` (18.01559). The SQL CHECKs in
  `migrations/0006_treatments.sql` and `migrations/0013_profile_children.sql` keep `× 18.0` as a looser
  backstop; the Rust guard (`× MGDL_PER_MMOL`) is the stricter one, so the CHECK is never hit by the app.
  Write path: Rust rejects `|x| > 9.978541556853346e306` before the write; SQL still accepts up to
  `|x| < 9.987184082568421e306`. Read path: a row stored with a value in that gap would pass the SQL CHECK
  and fail to decode. Application writes go through the Rust guard, so the app never stores a value in the
  gap. Nothing is released yet, so only development databases could hold such values.
- Treatment targets (`targetTop`, `targetBottom`) are stored with their own `target_unit`. Nightscout stores
  targets in mg/dL by convention, whatever the site units. t1scout pins v1 and import targets to mg/dL. A v3
  document that sends mmol/L targets with its own `units` keeps that unit: this v3 rule is **provisional**, to be
  checked against the AAPS NSClientV3 source (the temporary-target model and its `units` field) before the treatments v3 API ships.
  Output echoes a target as stored, together with its `units`.
- **A missing unit is pinned when the value is written**, never resolved when it is read; otherwise changing the
  site's display units would silently change stored values by a factor of 18.01559. At write time: a treatment's
  `glucose` uses the document's own `units`, else the site's display units at that moment; a profile store's
  `units`, else the profile's, else the site's. A `CHECK` makes a glucose value without a unit impossible. The
  Nightscout row remembers that `units` was absent, so output still omits it. Import uses the **source** site's
  display units. There is no silent mg/dL default anywhere. Profile units pin the same way: the document's
  `units`, else the site's; `units: ""` is absent; import uses the source site. `units_text` keeps `units` as
  sent. Store `units_text` keeps store `units` as sent, the same rule as profile `units_text`.
- Unit spellings (`mmol`, `mmol/L`, `mg/dl`, `mg/dL`, v1-status-032) parse to one enumeration; a non-canonical
  spelling is kept in the Nightscout row so output round-trips.

### 6. Clock and ids

- **Clock.** The change cursor (`modified_at`, Nightscout `srvModified`) comes from a single-row clock table ticked
  inside the write transaction: `max(now, last + 1)`. It is strictly increasing even when the wall clock goes
  backwards, gives **each written row its own stamp**, also inside a batch (so v3 history keeps a strict order within
  a 5 000-entry POST; documents of one request that update one row share its stamp), and after an import continues
  above the largest imported `srvModified` (mig-doc-007). A write request reserves the stamps of all its rows in
  **one statement** (a block `max(now, last + 1) ..= max(now, last + 1) + n − 1`), not one statement per row. Stamps stay below 10000-01-01 (v3 history sends
  them as HTTP dates); exhausting the clock is a write error (500), never a wrap or clamp. An import writes its rows through the
  collection services like any write and then, in the same transaction, sets their `modified_at`,
  `server_created_at` and `deleted_at` from the source (`import::restamp`, only for rows written in that
  transaction), raising the cursor to the largest imported `srvModified` and never lowering it. Imported
  `srvModified` stays below 2100-01-01 (`import::MAX_IMPORTED_STAMP`), so a full reservation still fits after the
  raise and one absurd source stamp cannot stop later writes: the core refuses a larger one, and the import engine
  imports it as absent and reports it. One reservation is capped at 20 000 stamps (the largest per-request
  row cap: treatments, two rows per v1 document); a larger count is a caller bug and fails the write (500) without
  moving the cursor.
- **Ids.** Core ids are UUID v7. Nightscout ObjectIds come from the `bson` crate; v3 identifiers are UUID v5 in
  Nightscout's namespace (v3-common-052).
- **Deterministic in tests:** the clock and both id sources can be fixed or sequenced; tests never sleep.

### 7. Caps

Each cap answers 400 with the API's error body unless noted, and each has a test.

| Cap | Value | Reason |
|---|---|---|
| Request body | 16 MiB after decompression (Nightscout, also after decompression: 50 MB entries/treatments, 1 MB elsewhere, v1-query-100) | Juggluco's 5 000 entries ≈ 1.7 MB; over the limit gets the API's body-limit answer |
| JSON values per request body | 1 048 576 (objects, arrays and scalars at any depth), counted while parsing | bounds the parsed body's memory (≈ 250 MiB worst case) before the per-document caps; a full 16 MiB body of entries is ≈ 800 000 values |
| Documents per write array | 10 000 for entries, treatments, profile, activity, devicestatus and food with v1-query-101's body (`Too many activity records` for activity) | as Nightscout for entries, activity, devicestatus and food; t1scout also caps treatments (KD-29) and profile (KD-50); Juggluco sends up to 5 000 and retries forever on non-200. Nightscout has no profile document cap; JSON-values cap 1 048 576 allows about 350 000 schedule items and about 1 s of writer lock (review measurement); no extra total-row cap at single-user scale. Pipeline answers 400 before core |
| `extra` per level | 128 KiB serialised; 256 keys per object, at any depth | bounded unknown data |
| `extra` per document | 512 KiB (all levels together) | |
| `extra` for `settings` | 1 MiB per document and per level; 4 096 keys per object | app settings (AAPS `aaps`, `aaps-state`) live almost entirely in `extra`; #131 checks these caps against synthetic fixtures of the public AAPS source shapes (`aaps`, `aaps-state`, pairing offer) |
| JSON depth per document | 32 (Nightscout: 1024, v1-query-102) | checked while parsing, so serde_json's own limit (128) is never reached |
| Objects / properties per document | 10 240 / 51 200 (v1-query-102) | Nightscout answers 500; t1scout 400 |
| Markup-bearing text per request body | 65 536 UTF-16 code units (v1-query-102) | charged only on markup-bearing strings; exactly 65 536 passes. Nightscout charges 65 536 per document |
| Text column | 1 024 characters by default; `notes` 16 384; names 256 | per column in the collection issue |
| Child arrays | profile stores 64; schedule items 288 per kind; `predBGs` 288 | |
| Filter leaves per request | 32 | Trio uses about 9 |
| Filter tree nodes per request | 128 | 4 × leaves; stops empty `And`/`Or` floods while allowing 32 `Not`+leaf pairs |
| Filter tree depth | 8 (the root is depth 1) | qs depth 5 plus the top level |
| Regex conditions per request | 4 | worst-case compile is a few milliseconds each; charged before compiling |
| `$in` / `\|` list | 100 items | xDrip4iOS uses 50 |
| Regex pattern | 256 characters | |
| Bind parameters per statement | 512 for client-driven queries, checked before building. Server-built batch writes use `WRITE_BINDS_PER_STATEMENT` (8 192, below SQLite's 32 766) | measured on #126: 512 binds per batch write halves its throughput |
| Sort keys per request | 8 | v3 sends one key; the core appends the row `id` |
| Delete chunk | 5 000 rows (`MAX_DELETE_ROWS`) | Nightscout cleanup DELETE can match 100k+ rows; an unbounded statement would hit the 10 s budget and hold the writer |
| Statement deadline | 10 s per statement | progress handler; a single long opcode may overshoot |
| Query string | 16 KiB | |
| v1 `count` | **clamped** to 100 000, not rejected | Nightscout Reporter sends 1 000 000; memory stays at one page (§4) |
| v1 read deadline | 30 s per request | reads may be anonymous |
| v3 `limit` | 1 000 (v3-search-040) | |

Depth, objects and properties are counted per document (one element of a v1 array body, or the v3 body), not per
body, as Nightscout's purifier counts them (`lib/server/purifier.js:54-56,152-155,178-181`): the root container is
depth 1 and object 1, arrays count as objects, and every object member and every array element counts as a
property; a root scalar counts nothing. They apply to every collection, `settings` included (KD-14), and to
migration (mig-src-004). A body whose document nests deeper than 32 is rejected while it is parsed.

### 8. Known differences from Nightscout

Each is covered by a compatibility case or a test, and the issue that implements it records it in the API spec it
touches.

- Filters and sorts only on implemented fields (Nightscout allows any field); everything the surveyed clients use
  is implemented.
- Known fields with wrong types are cast or rejected; spellings are normalised (`"120"` → `120`, dates to UTC ISO
  with milliseconds).
- A v1 write with an unparsable `created_at` answers 400 (Nightscout stores "now"). A missing one is still "now".
- Numeric strings where JavaScript `Number()` differs: `"0x10"`, `"0b11"`, `"0o7"` and `"Infinity"` are rejected,
  `"1e400"` (which `Number()` reads as Infinity) is rejected, and `""` or whitespace is never read as `0` (where §3
  doesn't drop the field, `""` answers 400).
- An explicit `null` on a modelled field is stored as absent. Output rules still emit `null` where Nightscout
  always does (v1 treatments always carry `carbs` and `insulin`, v1-treatments-007).
- `dateString`, `created_at` and (on `/api/v1/profiles` only) `startDate` filters compare instants, not strings
  (v1-entries-007, v1-query-065, v1-profile-005); a numeric string on an ISO date field is read as epoch ms.
  `/api/v1/profile` ignores `find`, as upstream (v1-profile-001).
- Profile `startDate` and `created_at` are output normalised (Nightscout keeps them as sent, v1-profile-022).
- Two string `_id`s that differ only in hex case are one id.
- Sanitiser output, wherever the compatibility cases show `ammonia` and sanitize-html differ.
- Output never keeps an event handler, a `javascript:`/`data:` URL, or a script/style/iframe/svg/math
  element; it may keep an allow-listed tag or an empty `href` that Nightscout drops.
- **KD-80** Sanitiser serialisation spelling: the same tags, attributes and text survive, with ammonia's spelling
  (`<img src="x">` not `<img src="x" />`, `<br>` not `<br />`, `<wbr>` not `<wbr></wbr>`, `&nbsp;` kept rather
  than U+00A0, empty `href=""` kept). A string within a text-column or `extra` cap before sanitising can exceed
  it after (nested lists expand about 2.25×) and answer 400 where Nightscout stores.
- **KD-81** HTML5 tree construction versus Nightscout's htmlparser2 tokenizer: orphan table parts unwrapped,
  `tbody` inserted, `<!b` / `<?b` treated as bogus comments, math/svg/template content dropped. Text can be lost
  here.
- **KD-82** When any `srcset` candidate is disallowed, t1scout drops the whole `srcset`. sanitize-html filters per
  candidate and keeps the allowed ones.
- **KD-83** Markup budget is 65 536 UTF-16 units per request body, charged once, answered 400. Nightscout charges
  65 536 per document, answers 500, and on treatments/profile POST/PUT charges twice (route pass, then storage
  pass on the sanitised output, each with a fresh budget). A body of two documents with 40 KiB markup each is
  accepted by Nightscout and rejected by t1scout at the second document. A treatments `notes` string whose first
  sanitised form exceeds 64 KiB is rejected by Nightscout's second pass and can pass t1scout's single charge,
  then meet the `notes` 16 384 column cap.
- **KD-84** Last-Modified is omitted when the instant has a negative year or lies after 9999-12-30T22:00:00.999Z
  (the end of jiff's range); Nightscout sends a `toUTCString()` that is not a valid HTTP date there. Extends KD-8;
  covered by the unit tests in `crates/t1scout-nightscout/src/http_date.rs`.
- **KD-89** A v1 entries read with an ascending `sort[date]` selects at most 1 000 rows (one keyset page), then answers
  them newest first. Nightscout selects `count` rows in that order. The answer has to be reversed before the first byte
  is sent, so it is bounded by one page; newest-first reads stream any `count` up to 100 000. Covered by
  `ascending_is_one_page_at_most` (`crates/t1scout-nightscout/src/v1/entries_list_tests.rs`) and
  [query.md](../api/v1/query.md#sorting). The same cap applies to a v1 treatments read with an ascending
  `sort[created_at]`, which answers oldest first: `Last-Modified` and the 304 need the newest answered row, the last one
  ascending, before the first byte. Covered by `plan_read_ascending_is_one_page_at_most`
  (`crates/t1scout-nightscout/src/v1/treatments_tests.rs`).
- **KD-90** A v1 profile read (`/profile`, `/profiles`) answers at most 1 000 documents (one engine search).
  Nightscout answers any `count`. Nightguard N16 asks for exactly 1 000; Trio, nsfitbit and xDrip4iOS ask for 1 or
  10. Profiles are multi-row documents, so the answer is built in memory, and one search bounds it. Covered by
  `list_answers_at_most_1000` (`crates/t1scout-nightscout/src/v1/profile_tests.rs`).
- **KD-91** (interim) A v1 profile POST or PUT whose profile `units` is absent or `""` answers 400 on `units`,
  because the server has no site display-units setting yet. Nightscout stores it and shows it in `DISPLAY_UNITS`.
  Loop L7 and Trio T9 always send `units`; a store `units` does not stand in for the profile's. Removed by #173 (site
  settings, which include units): it passes the site units into the profile translation, then the §5 pin applies
  (KD-54 unchanged). Covered by `post_without_units_is_400` and
  `post_profile_level_units_absent_store_units_present_is_400` (`crates/t1scout/src/v1_profile_tests.rs`).
- **KD-93** A v1 devicestatus query accepts only the mapped names (`DEVICESTATUS_FIELDS` in
  `crates/t1scout-nightscout/src/devicestatus/query.rs`). Unmapped names (`pump.clock`, `loop.enacted.timestamp`,
  `isCharging`, every key only in `original`) answer 400; Nightscout compares them as strings or as stored. Typed child
  fields compare typed at every depth. A KD-39 NULL column does not match `$exists` (KD-43). Nightscout
  `find[openaps.iob.iob]` matches any element of an `openaps.iob` array; t1scout compares the KD-42 column, which
  holds `openaps.iob[0].iob` only (`openaps_iob_array_filters_first_element_only`). A storage failure on GET answers
  500 `Query Error`, as the other v1 collections, where Nightscout answers 500 `[]`; no surveyed client parses that
  body. Covered by the tests in `crates/t1scout-nightscout/src/devicestatus/query_tests.rs`.
- **KD-94** v1 `status` as JSON or JS (`.json`, `.js`, `Accept: application/json` or `application/javascript`)
  answers 503 `{"status":503,"message":"Service Unavailable","description":"Site settings are not set"}` while the
  site's display units are not set: `settings.units` has no safe default, and a follower app shown the wrong unit
  shows every reading wrong. The server has no site settings yet (#173), so today every JSON/JS status answer is
  this 503; a fresh install keeps it until the owner sets the units. HTML and text still answer `STATUS OK`.
  Covered by `json_suffix_without_site_is_503` and `js_path_without_site_is_503`
  (`crates/t1scout/src/v1_status_tests.rs`).
- **KD-95** Where Nightscout's v1 `status` redirects to a badge on `img.shields.io` (`.png`, `.svg`, an `Accept`
  that picks `image/png` or `image/svg+xml`), t1scout answers 406 `406 Not Acceptable`, as for any type it does not
  serve: a redirect to a third party tells that host about the site and the client's address. No surveyed client
  reads the badge. An `Accept` header with one malformed entry is refused as a whole (406), where Nightscout skips
  the entry; no client sends one. Covered by `image_png_preferred_over_html_is_not_acceptable` and
  `unparsable_accept_is_not_acceptable` (`crates/t1scout-nightscout/src/v1/status_tests.rs`).
- **KD-96** v1 `status` reports t1scout's state, not Nightscout's configuration: `authorized` is always `null`
  (status never mints a JWT; Nightscout fills it for a valid `?token=`); `apiEnabled` is true when a legacy flag
  that accepts v1 writes is served (Nightscout: an API secret is configured; in t1scout device tokens write without
  one, and a set secret may be unusable while the `api-secret` flags are off); `careportal` in `settings.enable`
  (and `careportalEnabled`) needs a served flag that accepts treatment writes, none yet; `cors` is always in
  `enable`; `authDefaultRoles` is `"readable"` with public read on, else `"denied"`; `insecureUseHttp` is `false`.
  Units (`"mg/dl"` or `"mmol"`), thresholds (mg/dL; mmol/L values converted and rounded, mg/dL values as set; a value
  outside 1–1000 mg/dL reports the default) and `customTitle` come from the site settings; every other key is
  Nightscout's default. No surveyed client reads `authorized` or `apiEnabled`. Covered by the document tests in
  `crates/t1scout-nightscout/src/v1/status_tests.rs`.
- Dotted filters only for modelled nested fields; JavaScript-only regex syntax answers 400.
- Write-size errors (objects, properties, markup) answer 400 instead of Nightscout's 500; the `extra` caps, which
  Nightscout doesn't have, answer 400 too.
- A request body with more than 1 048 576 JSON values answers 400; Nightscout bounds bodies only by size.
- v3 sort ties, and the v3 order when `sort` is absent, follow the core row `id` (insertion order), not
  Nightscout's `identifier, created_at, date, _id` (v3-search-031).
- The pages of a large v1 read are not one snapshot: a write between pages may show up.
- The §7 caps: body size, v1 `count` clamp, JSON depth 32 instead of 1024, `extra` size.
- **KD-1** v1 dates (`created_at` of treatments and devicestatus, and treatment `eventTime`): a numeric string at or after `946684800000`
  (2000-01-01, after truncation toward zero) is read as epoch ms; a smaller one answers 400. Nightscout v1 reads
  numeric strings with moment: `"2026"`/`"20260115"` as an ISO date, `"120"` through `Date()` as year 120,
  `"1768464000000"` not at all (stores now). Product decision, pending the maintainer's answer on #125 (the
  alternative, reading every numeric string as epoch ms, stores a different instant than Nightscout for `"2026"`,
  `"20260115"` and `"120"`).
- **KD-2** v1 dates, including entries `date` and `dateString` and treatment `eventTime`: strings only JavaScript `Date()` reads
  (`"Thu Jan 15 2026 08:00:00 GMT+0000"`, `"2026/01/15 08:00"`) and ASP.NET `"/Date(1768464000000)/"` answer 400.
- **KD-3** v1 dates, including entries `date` and `dateString` and treatment `eventTime`: booleans, arrays and objects answer 400 (Nightscout:
  now, or a date built from the array or object). Exception: v1 treatments and profile `created_at` `false` is
  JS-falsy and becomes now; entries `date` / `dateString` `false` stay 400.
- **KD-4** v3: a `date` or `created_at` value that is an array answers 400 (Nightscout uses the first parseable
  item). The `date` → `created_at` fallback itself (v3-common-060) works as in Nightscout.
- **KD-5** date forms moment reads that answer 400: ISO `T24:00:00`, week dates (`2026-W03-4`), ordinal dates
  (`2026-015`), year-month (`2026-01`), a space before `Z`, more than 9 fraction digits. An RFC 2822 string whose
  parsed civil year is below 1950 answers 400. That includes 3-digit years `000`–`049` (read as 1900–1949; moment
  reads `026` as 2026), 4-digit years below 1000 (moment maps by value: `0026` → 2026, `0999` → 2899, `0001` →
  2001), and 4-digit years 1000–1949 that Nightscout accepts as written (`15 Jan 1926`). 3-digit `126` is 2026 and
  is accepted. 2-digit years stay RFC 2822 (`26` → 2026, `99` → 1999). v3 still rejects a result before 2000
  (v3-common-061). The matrix rows pin these answers.
- **KD-6** UTC offsets beyond ±24:00 or with minutes above 59 (ISO and RFC 2822) answer 400. In v3 such an offset
  already fails v3-common-063 unless the client also sends `utcOffset`.
- **KD-7** accepted though moment rejects them (v3; in v1 `Date()` also takes lowercase): ISO with lowercase `t`/`z`,
  second `60` (read as 59).
- **KD-8** instants outside jiff's range (−9999-01-02T01:59:59Z … 9999-12-30T22:00:00.999Z, epoch ms
  −377 705 023 201 000 … 253 402 207 200 999) answer 400; JavaScript reaches ±8.64e15 ms (year 275 760). In v3 this
  includes millisecond values just below 2000 (`946684799999` × 1 000).
- **KD-9** fields stored as INTEGER (e.g. `utcOffset`) reject fractions and values outside i64; Nightscout stores
  any number. Applies to v1 and v3 (v3 `utcOffset: 90.5` passes Nightscout's v3-common-063 and answers 400 here).
- **KD-10** keys that are canonical array indices (`"0"`, `"12"`: decimal integers 0 … 2³²−2 without leading zeros)
  keep their sent order. `JSON.parse` puts them first, in ascending numeric order. This matters only for profile
  store order (#129).
- **KD-11** numbers in unknown fields (`extra`): integers beyond ±(2⁵³−1) that still fit i64/u64 keep their exact
  digits (`JSON.parse` rounds them to a double); integers beyond i64/u64 become doubles as in `JSON.parse`.
  Any double in `extra` is written in serde_json's spelling: `1e+20` where JavaScript writes
  `100000000000000000000`, `1e-6` where it writes `0.000001`. The values are equal; the text differs.
- **KD-12** a lone UTF-16 surrogate escape (`"\ud800"`) is malformed JSON (serde_json rejects it; `JSON.parse`
  accepts it).
- **KD-13** the malformed-JSON message is t1scout's own (`malformed JSON at line L column C`, positions in bytes),
  not the V8 parser text, which can quote the body.
- **KD-14** the depth, object and property caps also apply to `settings`, which Nightscout doesn't purify
  (v3-common-013).
- **KD-15** a body that isn't valid UTF-8 is malformed JSON (v1 400 in v1-query-104's shape, v3 500 per
  v3-common-011); body-parser replaces invalid bytes with U+FFFD and accepts the body.
- **KD-16** a number beyond the double range (`1e400`, `-1e400`) is malformed JSON (serde_json rejects it;
  `JSON.parse` reads it as ±Infinity). A number that underflows (`1e-400`) is 0 in both.
- **KD-17** a v1 entries batch is stored all or nothing (one transaction, §1): when one document fails, none is
  stored and the answer is 500. Nightscout's ordered `bulkWrite` keeps the documents before the failing one.
- **KD-18** v1 entries dedup compares `sysTime` as an instant, not as text (differs only for imported documents with
  another spelling). Of several stored entries with one key, the oldest (smallest core id) is updated and answered;
  Nightscout updates the first in natural order but may answer the `_id` of the last one `find` returns.
- **KD-19** `isValid: true` is not kept as a field (validity is `deleted_at`; this also applies to treatments). A `$set` merge whose resulting `extra`
  exceeds a §7 cap answers 400 (Nightscout has no cap). `date: null` or no `date` on a merge keeps `measured_at`.
- **KD-20** a v1 array entry without `date` takes `measured_at` from `dateString`, and reads output it as `date`
  (Nightscout stores no `date`; the POST answer is the posted document in both). With neither, 400 naming `date`
  (Nightscout stores `sysTime` = now: a value of unknown age shown as current).
- **KD-21** v1 entries `_id` edge cases. An ObjectId `_id` matches a stored 24-hex string id in any case (one id,
  §2): an untyped entry merges into it, a typed entry that would insert with it answers 500 (duplicate id).
  Nightscout inserts a second document in both cases (an ObjectId and a string are different `_id`s). Within one
  request, rows the request already wrote win key matches over stored rows after an `_id` merge changed their
  `type` or `sysTime`, and a stored row re-keyed that way no longer matches its old key. The key lookup returns only
  the oldest stored row per key (KD-18), so when that row was re-keyed earlier in the request, a later document with
  the old key inserts even if a newer stored row still has that key (Nightscout would update the newer row).
- **KD-22** Regular expressions run on the `regex` crate (linear time). Syntax it lacks (lookaround, backreferences,
  possessive and atomic groups, `\Q…\E`, recursion, `\cX`, a bare `{`) answers 400 before SQL runs. Constructs
  `regex` accepts with a different meaning than MongoDB PCRE (possessive quantifiers such as `a*+`, `(?R)`) are
  rejected too. A pattern whose compiled size exceeds 1 MiB gets a 400 (`\w{20}` ok, `\w{24}` rejected).
  Nightscout hands `$regex`/`re` to MongoDB (`v1-query-041`, `v3-search-011`), where an invalid pattern is a 500
  (`U-search-2`). `\d \w \s \b` are Unicode-aware and `$` matches only at the end of the text (MongoDB PCRE: ASCII
  classes; `$` also before a final newline).
- **KD-23** `$regex`/`re` on a non-text field (numbers, instants, booleans) answers 400 (`InvalidQuery::Operator`).
  MongoDB matches only strings, so Nightscout returns no documents for numbers and matches ISO strings where dates
  are stored as strings.
- **KD-24** `$exists: true` does not match a field sent as `null`, because `null` is stored as absent (§8).
  `$ne` and `$nin` match documents without the field, as in MongoDB.
- **KD-25** `UUID_HANDLING` is always on (Nightscout's default). t1scout has no switch. Any non-empty string `_id`
  that is not 24 hex characters becomes `identifier`, rule 1 also matches a string `_id` equal to the identifier,
  and `find[_id]=<UUID>` matches `identifier`.
- **KD-26** Of several stored treatments that match one upsert key, the oldest (smallest core id) is replaced;
  Nightscout replaces the first in natural order. The treatments dedup compares `created_at` as an instant
  (upstream compares the stored ISO string; the two differ only for imported or v3 documents with another
  spelling). Amounts compare as numbers; imported string amounts (mig-doc-011) match their numeric value
  (upstream type-sensitive `$eq` would insert a duplicate).
- **KD-27** A v1 treatments write is all or nothing. Upstream's ordered `bulkWrite` keeps the documents before a
  failing one. The preBolus path also keeps the documents before the failing one and never writes those after it;
  the failing document's main row may stay when only its companion failed.
- **KD-28** An ObjectId `_id` (rule 2) replaces a stored string-form `_id` of any hex case in place, keeping the
  row's identity, and stores the id as ObjectId. Upstream inserts a new ObjectId document and deletes only the
  lowercase and the as-sent spellings of the string form.
- **KD-29** a v1 treatments write of more than 10 000 documents answers 400 `Too many treatments` (v1-query-101
  shape). Nightscout has no such cap. A document with `preBolus` and carbs becomes two core rows, so the core
  write cap is 20 000 rows.
- **KD-30** In-request carry: t1scout carries `srvCreated` and `identifier` from the planned state of a row written
  earlier in the same request. Upstream carries from the pre-request stored state.
- **KD-31** t1scout skips the preBolus companion when the parent has no carbs. Upstream still creates it and
  stores `carbs: ""`, with no `utcOffset` and no `isAnnouncement`. Careportal sends carbs; skipping stops a
  no-carbs parent overwriting an unrelated row at `created_at + preBolus` with `carbs: ""`. Withdraw only on a
  client-source citation.
- **KD-32** an unparsable v1 entry `date` or `dateString` answers 400 naming that field. Nightscout writes
  `sysTime` null / `utcOffset` NaN and does not fall back from a truthy bad `dateString` to `date`. With KD-17 one
  bad document fails the whole batch; Juggluco retries a non-200 forever (§7).
- **KD-33** v1 entry `date` and treatment `date` are cast with `Instant` to epoch ms (numbers, numeric strings
  per KD-1, ISO, RFC 2822). The stored value and the later POST answer are a number. Nightscout stores `date` as
  sent, including strings. Fractional ms are truncated (Instant / TimeClip). A sent entries `mills` is stored and
  echoed but reads order by `date` (Nightscout v1 GET sorts by `mills` when present, else `date`; nothing sorts
  on `extra`).
- **KD-34** a non-string v1 entry `type` answers 400 naming `type` (Nightscout 500, v1-entries-056). Nightscout
  purifies and type-checks every document before any date work, so in a batch the index of the first reported
  error can differ from Nightscout's.
- **KD-35** v1 entry `date` / `dateString` and treatment `date` `""` and JS-falsy numbers (`0`, `-0`, `0.0`) are
  treated as absent and stored as absent (omitted). On entries they are also absent for the `sysTime` choice.
  Detection is on the JSON value before any cast. Nightscout skips `""` and `0` for entries `sysTime` (falsy) and
  echoes them as sent; Nightscout stores treatment `date` as sent. A truthy fraction such as `0.4` is not falsy
  and casts to instant 0. `date: 0` with a `dateString` fills `measured_at` from `dateString` (KD-20); `date: 0`
  with no `dateString` on insert answers `MissingDate` (KD-20); a merge keeps `measured_at` (KD-19). `false` stays
  a 400 (KD-3); no client sends it.
- **KD-36** a numeric-string v1 entry `dateString` is read as epoch ms (`Instant` / KD-1). Nightscout `parseZone`
  rejects it (`sysTime` null). KD-1 was written for v1 `created_at`; this row applies the same product rule to
  entries `dateString`.
- **KD-37 unused.**
- **KD-38** a v3 delete of several stored forms of one entry gives each written row its own `srvModified`.
  Nightscout writes one `srvDates.next()` onto every form.
- **KD-39** A typed devicestatus column (`uploader.battery`, `pump.reservoir`, `pump.battery.percent`, `pump.clock`,
  `openaps.iob` / `openaps.iob[0].iob`, `loop.iob.iob`, `loop.cob.cob`, `loop.enacted.timestamp`,
  `loop.failureReason` capped at 16 384 characters, and Nightscout `uploaderBattery`) is NULL when the sent value
  has another type, fails the ADR §5 cast, or exceeds the text cap. The full original document keeps the sent
  value. The document is stored. Conversion logs the field path at `debug`, never the value. This is a collection
  rule for every devicestatus write path (v1 POST now; v3 create and legacy import later use the same converter).
  This differs from KD-9 and KD-70: those INTEGER / typed-column rules answer 400. Devicestatus uploaders retry a
  non-200 with the same queue, so rejecting one status leaf would stall later statuses; the full original is kept,
  so nothing is lost. A NULL column from this rule does not match `$exists`. `_id` and `created_at` still answer 400.
- **KD-42** Devicestatus (maintainer decision on #128, “full”). Core child tables keep a presence row when
  `uploader`, `pump`, `loop` or `openaps` is a JSON object, and hold typed columns for the common device fields:
  `uploader.battery` (INTEGER), `pump.reservoir` (REAL), `pump.battery.percent` (INTEGER), `pump.clock` (instant),
  `openaps.iob.iob` (REAL; when `openaps.iob` is an array, `openaps.iob[0].iob`), `loop.iob.iob` (REAL),
  `loop.cob.cob` (REAL), `loop.enacted` present (INTEGER 0/1) and `loop.enacted.timestamp` (instant),
  `loop.failureReason` (TEXT ≤ 16 384). Predictions and `pump.extended` stay JSON only. Top-level `uploaderBattery`
  stays a Nightscout column on `ns_devicestatus` (ADR §2). The Nightscout row also stores `original`: the complete
  document after parse, caps, sanitising and predBGs truncation, JSONB, capped at 512 KiB and 256 keys per object.
  String leaves are sanitised by the shared pipeline step before any typed leaf is read, so the typed text columns
  (`loop.failureReason`) hold the sanitised text too. Truncated predictions and sanitised markup are how `original`
  differs from the bytes sent; a sent `utcOffset`, `srvModified` or `srvCreated` is not kept (KD-44). Typed
  columns are the query and core-service source; `original` is the reconciliation copy. Nothing filters, sorts or indexes on `original`. Casts of typed device leaves follow KD-39.
  This is the recorded exception to decision 3 (`extra` holds only unmodelled fields) for this write-once
  collection. Dropping the Nightscout layer drops `original` and keeps the typed core columns. One AAPS user at a
  5-minute cadence stores about 3 KB per typical document (4×48-point `predBGs`) and about 11 KB at the 288-point
  cap, about 0.4–1.2 GiB per year. Retention is #428 (delete old device status by age in chunks).
- **KD-43** `$exists` on `uploader` / `pump` / `loop` / `openaps` / `loop.enacted` matches a JSON object only. A
  non-object value lives in `original` and does not match presence. A KD-39 NULL column does not match `$exists`.
  The query slice implements the filter; this store writes presence this way.
- **KD-44** A v1 devicestatus write is all or nothing (one transaction) for conversion failures that still reject
  (`_id`, `created_at`, parent `device`, a non-boolean `isValid`, Nightscout identity fields, `original` caps).
  Nightscout `insertMany` can keep earlier documents of a failing batch. A KD-39 NULL column does not fail the batch.
  `utcOffset` never rejects: as Nightscout (`lib/server/devicestatus.js`), it is the zone of `created_at`, 0 when
  `created_at` is missing, JS-falsy, a number or has no zone; a sent value is dropped from the typed path and from
  `original`. (`created_at: 0` becomes now in t1scout and 1970-01-01 in Nightscout; the offset is 0 either way.)
  `isValid: false` stores the document soft-deleted (hidden from a read that does not name `isValid`). Client-sent
  `srvModified` / `srvCreated` are dropped; the stamps come from the row.
- **KD-45** `original` over 512 KiB or 256 keys in one object answers 400. Nightscout has no such cap.
- **KD-50** a profile write of more than 10 000 documents answers 400. Nightscout has no such cap. The JSON-values
  cap of 1 048 576 allows about 350 000 schedule items and about 1 s of writer lock (review measurement); there is
  no extra total-row cap at single-user scale. The pipeline answers 400 before core.
- **KD-51** a v1 profile batch is stored all or nothing (one transaction). Nightscout ordered `insertMany` partial
  success is unverified.
- **KD-52** profile ordering compares `startDate` as instants; Nightscout compares the stored value by BSON type
  and string order.
- **KD-53** unrecognised profile, store or treatment `units` answers 400; import skips the document. Nightscout stores
  `units: "foo"`. Nightscout `getUnits` treats any string containing `mmol` as mmol/L. A dropped treatment
  `glucose` does not 400 on unknown `units`.
- **KD-54** profile `units: ""` is pinned as absent; `units_text` keeps `""`. Treatment glucose `units: ""` pins
  the site units and keeps `units` as `""`. Nightscout stores `""`. `getUnits` does not treat `""` as mmol.
- **KD-55** Nightscout reads schedule `time` only when it is truthy, and then with `parseInt` (seconds ignored;
  `"1:5x"` becomes 5; `"24:00"` becomes 86400; a non-string truthy `time` throws on load). t1scout: JS-falsy
  `time` uses `timeAsSeconds`; a `H{1,2}:MM[:SS]` string wins, including over a conflicting or junk
  `timeAsSeconds`; minutes and seconds must be `00..=59`; any other truthy `time` answers 400 on `.time` even
  when `timeAsSeconds` is valid. `"24:00"` and `parseInt` leftovers answer 400. When a valid `time` and a valid
  `timeAsSeconds` disagree, t1scout uses `time`; Nightscout's server and web do the same, but Loop and Trio
  schedule from `timeAsSeconds`, so against Nightscout they would keep the posted `timeAsSeconds`. Every known
  uploader sends matching pairs. Posted `time` text is stored on `ns_profile_schedule.time_text` only when it
  differs from the canonical `HH:MM` of the stored seconds (`"{:02}:{:02}"` of hours and minutes). Canonical
  `"00:00"` is omitted; `"0:00"`, `"01:00:30"` and `"00:00:00"` are kept. The stored seconds stay the single
  source of the instant. Output emits stored `time` text when it was sent, and `HH:MM` from `seconds` when
  `time` was absent. Output adds keys the input lacked: `time` absent or falsy becomes `HH:MM`; `timeAsSeconds`
  absent is filled from `seconds`; when `seconds % 60 != 0` and `time` was absent, `time` is minute-truncated
  and `timeAsSeconds` stays exact. A conflicting or junk `timeAsSeconds` is not kept; output derives it
  from the stored seconds.
- **KD-56** `startDate` that is not a string, finite number, or `null` answers 400; Nightscout `validateStartDate`
  throws (500, v1-profile-022). An unparsable string answers 400; Nightscout stores the string.
- **KD-57** a posted profile `_id` that is not 24-hex answers 400 `Invalid _id format`; t1scout omits Nightscout's
  `Got: <value>` (v1-profile-021). The same holds for a devicestatus `DELETE /{id}` whose id is neither 24-hex nor
  `*` (v1-devicestatus-040).
- **KD-58** modelled profile numbers posted as JSON strings are stored as REAL/INTEGER; output emits the posted
  string. Nightscout stores the value as sent. Non-numeric strings answer 400. A numeric string longer than
  1 024 characters answers 400 on that field. Modelled store numbers posted as null are omitted on output.
  Loop L7 posts `carbs_hr` and `delay` as `"0"`.
- **KD-60** a v3 replace ignores a body `_id` different from the stored one (U-doc-1 Mongo 500 is not reproduced).
- **KD-61** PUT `_id` fallback matches a row whose stored identifier is SQL NULL, including a source JSON `null`
  (Nightscout `identifyingFilter` requires the field not to exist). PUT of a lowercase path against an
  identifier-less uppercase 24-hex string `_id` finds the row (`ns_id_match`, one id) and answers 400 `Immutable`
  on `identifier`; Nightscout would not match that string `_id` and would insert. On v3 read and DELETE, a
  lowercase hex path finds (and permanent delete removes) an identifier-less uppercase 24-hex **string** `_id`;
  Nightscout `idForms` matches the ObjectId, the lowercase string and the spelling asked for, so that path
  answers 404.
- **KD-62** a v3 settings PUT body `_id` that is not a non-empty string of at most 1 024 characters answers 400.
  `_id: null` is treated as absent and gets a generated ObjectId. Nightscout v3 insert stores a client `_id` as
  given (`generic/create/insert.js:35`, `storage/mongoCollection/modify.js:14`): a number, boolean, `""` or
  object `_id` is stored as sent (an array or a `$`-key object answers 500 `Database error`); `_id: null` makes
  the driver generate an ObjectId. On replace, any different `_id` answers 500 (U-doc-1). Dropping a non-string
  `_id` and storing a generated one is v1 only (`dropEmptyId` in `lib/server/entries.js:331`,
  `treatments.js:448`; nothing under `lib/api3` calls it).
- **KD-63** a v3 settings PUT field whose JSON type does not match the column (`app`, `subject` or `modifiedBy`
  not a string; `isReadOnly`, `readOnly` or `readonly` not a boolean) is kept in `extra` under its key and the
  column is NULL. JSON `null` is stored as absent. A JSON `null` in `app` / `subject` / `modifiedBy` / flags is
  read back as absent (Nightscout returns `null`).
- **KD-70** activity fields kept as typed columns reject values Nightscout would store (wrong type, `"n/a"` on
  `bpm`, unparsable `created_at`). API answers 400; import skips and reports the document (mig-doc-010). Nightscout
  stores activity without a schema.
- **KD-71** v1 treatments `Number()` fields (`glucose`, `targetTop`, `targetBottom`, `carbs`, `insulin`,
  `duration`, `percent`, `absolute`, `relative`, `preBolus`): a value `Real` can't cast, including whitespace-only
  strings, booleans, arrays and objects, answers 400 naming the field; Nightscout drops it, or stores 1 for
  `true`. `absolute` / `duration`: `null` is absent (Nightscout stores 0); `""`, whitespace and booleans answer
  400 (Nightscout stores 0).
- **KD-72** PUT with `preBolus` and carbs keeps carbs on the parent and writes no companion; Nightscout drops
  the carbs (v1-treatments-040).
- **KD-73** PUT numeric `0` `created_at` becomes now; Nightscout stores 1970-01-01. Other falsy values already
  become now upstream.
- **KD-74** PUT with an array body answers 400. Nightscout `save` validates no shape and `replaceOne` of an
  array fails as 500 `Mongo Error`.
- **KD-75** RFC 2822 strings that are not ISO 8601 are parsed with `jiff::fmt::rfc2822`, not moment. Relative to
  Nightscout, observed behaviour pinned by the matrix:
  - Accepted though moment rejects: any letter case on weekday, month, and zone names
    (`thu, 15 jan 2026 08:00:00 gmt`); second `60` (read as 59); military zones and unknown 3–5 letter zones as UTC
    (`A`, `M`, `UTC`, `XXX`); no space after the weekday comma (`Thu,15 Jan ...`); space before the comma
    (`Thu , 15 Jan ...`); spaces around the time colons; nested trailing comments.
  - Rejected though moment accepts: weekday without a comma (`Thu 15 Jan 2026 08:00:00 GMT`); comments anywhere
    except one trailing comment after the zone; a second trailing comment; `GMT(comment)` with no space; JavaScript
    whitespace inside the string that is not ASCII (inner U+00A0).

  Well-formed HTTP dates, numeric `±HHMM`, `UT`/`GMT`/`Z`/`z`, and the obsolete North-American zones produce the
  same instant and offset as Nightscout. Leading and trailing JavaScript whitespace is stripped with the existing
  helper before the parse.
- **KD-76** treatments typed-filter differences. A `find` / v3 filter on an unmapped treatments name,
  including extra-only query-coercion fields (`amount`, `programmed`, `unabsorbed`,
  `insulinNeedsScaleFactor`, `absorptionTime`, `percentage`, `timeshift`, `automatic`,
  `isBasalInsulin`, `mills`, `endmills`), answers 400 (Nightscout filters any field). `relative`,
  `preBolus`, `isAnnouncement`, `readOnly` and `readonly` compare typed; upstream's coercion table
  (v1-treatments-006) leaves them strings, so `find[relative]=5` matches nothing upstream and matches
  a stored `5` here.
- **KD-77** GET of activity `created_at` is canonical UTC ISO of the stored Instant. Nightscout GET returns
  `created_at` as sent (`+02:00` stays `+02:00`). `created_at_text` is omitted because no client relies on the
  spelling.
- **KD-78** Food fields kept as typed columns reject values Nightscout stores (wrong type, unparsable number
  including `"NaN"`, fractional `position`). Nightscout food is schemaless. **API writes** (v1 and v3) answer
  **400**. **Import:** an uncastable numeric field (`portion`, `carbs`, `fat`, `protein`, `energy`, `gi`),
  `position`, or hidden flag (`hidden`, `hideafteruse`) is imported **as absent** and **reported per field**
  (collection, `_id`, field, reason, never the value); the document is still imported. Castable strings (`"15"`,
  `"false"`, `"3"`, `"99999"`) are stored as the typed value; original spelling is not kept. On import a
  fractional or trailing-junk `position` (`"3.5"`, `"3abc"`) is dropped, while Nightscout’s quickpick reads it
  with `parseInt` as 3, so such a quickpick moves to the end of the list. Import without `created_at` takes
  `occurred_at` from `date`; a document with neither is skipped and reported (`occurred_at` NOT NULL). Boolean
  spelling lost on round-trip is part of this KD.
- **KD-79** v3 food and treatments fallback dedup (v3-doc-004 (c), v3-doc-005) compares `created_at` as an
  instant, not as the stored spelling. Nightscout’s fallback is a literal `$eq` on the stored text. Rows
  written by v1 POST carry `toISOString()` (ms, `Z`) and match either way. An imported row with another
  spelling of the same instant matches in t1scout and does not match in Nightscout, so a re-post replaces
  that food or treatment instead of adding one. Same choice as KD-18 and KD-26. See U-doc-2. For treatments,
  `eventType` is compared as exact, case-sensitive text. KD-26’s v1 amount and client-id terms do not apply
  to v3 fallback (c). v1 stores `created_at` per v1-treatments-023. A non-string or empty `eventType` means
  no fallback (a documented deviation: upstream would `$eq` a numeric `eventType`). `ns_treatments` stores a
  `""` identifier as sent and v3 POST dedup does not match it. The v3 default
  sort (v3-search-031) also orders `created_at` by that instant: MongoDB sorts the stored string. v3 writes
  (v3-common-060, `…SSSZ`) and v1 `toISOString()` agree either way; imported rows with offsets or other
  spellings can sort differently. The v3 food default `_id` order is `(id_kind DESC, ns_id)`: strings before
  ObjectIds, then the stored `_id` text. A v3 food or treatments field whose JSON type does not match the column
  (`app`, `subject` or `modifiedBy` not a string; `isReadOnly`, `readOnly` or `readonly` not a boolean) is
  kept in `extra` under its key and the column is NULL, same rule as KD-63. JSON `null` is stored as absent.

## Alternatives considered

- **Typed columns plus the whole document as JSON** (backlog decision 1, #122). Rejected: the JSON becomes the real
  schema, queries need a JSON fallback, and the Nightscout shape spreads into the core.
- **Filtering on `extra` as a fallback** for fields without a column. Rejected: unindexed, untyped, and it would make
  any client field part of the query surface; adding a column is cheap.
- **Converting glucose values to mg/dL on write.** Rejected: floating-point round trips change the value a client
  sent (§5).
- **One generic `ns_documents` table** for all collections. Rejected: polymorphic rows can't use foreign keys or
  per-collection constraints.

## Consequences

- Every stored value has a real type, and every query a real index; the schema documents itself.
- The core knows nothing about Nightscout. Dropping the legacy APIs removes one module; dropping API v3 later
  removes one crate and the `ns_*` tables in one migration.
- Some Nightscout behaviour changes at the edges (§8), always toward rejecting bad input with a 400 rather than
  storing it.
- Migration casts modelled fields on import and skips, with a report, documents it can't cast
  ([documents.md](../migration/documents.md), [report.md](../migration/report.md)). Unknown fields still
  round-trip through `extra`.
- Every new client filter needs a column and tests first: a deliberate cost.
- Follow-up work: the workspace split, the shared pieces (clock, id sources, cast adapters, glucose type, write
  pipeline helpers, caps), then the query builder (#134) and the collections (#126–#132).

## Amendment (2026-12-22): Nightscout-layer state that is not a collection

Nightscout-layer state that isn't a collection (e.g. legacy flags) also uses `ns_<name>` and
`<version>_ns_<name>.sql`, and is dropped with the layer. This refines §2, where `ns_*` tables are
described as 1:1 with a core table.

## Amendment (2026-12-29): timestamped migration versions

Migration files keep the `<version>_<name>.sql` form. Versions 0001–0030 (0029 unused) are four-digit
numbers; later migrations use a UTC timestamp `YYYYMMDDHHMMSS`.

## Amendment (2027-01-02): durability, `synchronous = FULL`

Every connection runs WAL with `synchronous = FULL` (`db::sqlite_connect_options`). With `NORMAL`, COMMIT
appended to the WAL without flushing it, so a power cut (not a process crash) could undo the last commits. The
database stayed consistent, but an uploader that had received 200 would not resend them. `FULL` flushes the WAL
at every COMMIT, so a 2xx means the write is on disk, as long as the disk honours flushes. Checkpoints flush the
same way under both settings; the only added cost is one flush per committed transaction, not per row.

**Where the flush is paid.** Reads pay nothing. Each write request is one `BEGIN IMMEDIATE` transaction, so the
cost is one flush per request: a v1 POST array pays one flush for all of its documents (chunked INSERTs at
`WRITE_BINDS_PER_STATEMENT`). A delete-by-filter and the chunked device-status delete pay one per chunk of at
most `MAX_DELETE_ROWS` (5 000). An import keeps this cheap by writing many documents per transaction.

**Measured** with the ignored test `entries::tests::synchronous_normal_vs_full`: the real v1 entries write path
(lookups, clock tick, inserts, audit row, COMMIT) on fresh databases, NORMAL and FULL alternating over two
rounds, two runs. The disk is ext4 on a WSL2 virtual disk on an SSD host, not bare metal. One 4 KiB `O_DSYNC`
write takes about 9 ms there, so the flushes do reach the host. Ranges across the four samples per setting:

| Measurement | NORMAL | FULL |
|---|---|---|
| Single upload (one entry), median | 0.7–1.2 ms | 7.9–8.5 ms |
| Single upload, p95 | 1.5–5.5 ms | 10–16 ms |
| Back-to-back uploads per minute | 29 000–46 000 | 5 900–7 300 |
| Import of 105 000 entries (one year at 5 min) in requests of 5 000 | 2.2–3.2 s | 1.7–2.9 s |
| Slowest of those 5 000-entry requests (writer-lock hold) | 150–255 ms | 105–200 ms |
| Same import in requests of 100 | 4.7–7.9 s | 13.9–17.4 s |
| One upload started 5 ms into a 5 000-entry request (second run only) | 82–112 ms | 135–150 ms |

An uploader sends a few requests a minute and tolerates seconds of latency, so about 8 ms per upload is no
concern. A well-batched import is not measurably slower (the run-to-run spread is larger than the difference).
Only a chatty backfill of small requests slows down, by
about one flush (about 8 ms here) per request, still well under a minute for a year of data. The writer lock is
never held near the 5 s busy timeout that a concurrent upload waits on.

**Decision rule:** keep FULL while the median single upload stays well below 100 ms, a 5 000-entry import stays
within about 1.5× of NORMAL, and the slowest request stays far below the busy timeout. **Revisit** if a
measurement on real slow storage (an SD card in a small home server) shows a median single upload above about
100 ms, or a 5 000-entry request whose lock hold approaches the busy timeout. The alternative is NORMAL, which
trades the last commits on power loss for speed. There is no setting for it: at single-user scale one safe
default is enough.

**Slow storage:** these numbers do not include an SD card. This machine cannot simulate one honestly
(block-level throttling needs root or Docker). On the hardware, put `TMPDIR` on the SD card and run:

```bash
mkdir -p /path/on/sd-card/bench-tmp
TMPDIR=/path/on/sd-card/bench-tmp cargo test --release -p t1scout-nightscout synchronous_normal_vs_full -- --ignored --nocapture
```

Every line prints the directory used. On tmpfs (often `/tmp`) a flush does nothing and both settings look alike.

## Amendment (2027-01-02): copy before migrations

`Store::open` copies the database before it applies pending migrations to one that already has a schema. New
databases, normal starts and databases from a newer version (which sqlx refuses) get no copy. There is no setting.

- **How:** SQLite's `VACUUM INTO` on a pooled connection, into a `.partial` file with the database's file mode. The file is
  flushed, opened read-only for `PRAGMA integrity_check`, its applied migrations are compared with the source's, and
  only then is it renamed. SQLite's online backup API was rejected: sqlx does not wrap it, so it needs `unsafe` calls.
- **If the copy fails**, no migration runs and the server exits. Free space is not checked beforehand (std can't);
  a full disk makes `VACUUM INTO` fail, which has the same effect.
- **Name:** `<file>.before-upgrade-schema-<version>-<UTC time>`, where the version is the highest applied migration.
  Copies are ordered by version, then time, because a board without a battery-backed clock can start with a wrong time.
- **Half-upgraded databases are never copied.** Each migration file commits on its own, so a failed upgrade can leave some
  of them applied. The server doesn't serve such a database, so nothing is written to it and the copy from before the
  upgrade stays exact; the next start just continues. `PRAGMA user_version` tells the two apart: it holds the number of
  applied migrations at the last complete upgrade (0: not recorded yet). It is written before the first copy and after
  every complete upgrade, and a start that can't write it fails. Nothing else may use `user_version`,
  and migrations can't use `-- no-transaction`: the count relies on each file committing with its bookkeeping row.
- **Finding the copy from before an unfinished upgrade:** `VACUUM INTO` carries `user_version` along, so it is the newest
  copy with the same value as the database. Names alone are not enough: after going back more than one version, another
  copy can have a higher schema.
- **Removing old copies** happens only after a successful upgrade: the copy from before it and the newest other one (by version, then time) stay.
  If that copy is gone, nothing is removed.
- **Cap:** with five copies present, a start that would make another one stops before copying, so a restart loop can't
  fill the disk.

The owner's steps are in [docs/deploy/docker.md](../deploy/docker.md#upgrades-and-going-back). Copies share the disk with
the database and are not backups.
