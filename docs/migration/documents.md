# Documents: field mapping, identity and re-runs

How documents from the data collections (entries, treatments, devicestatus, profile, food, activity, settings)
are written into t1scout. Roles and subjects are in [access.md](access.md). The storage schema itself (typed
columns; unknown fields in the Nightscout layer's `extra`) is [ADR 0006](../adr/0006-storage-schema.md). This file
says what migration hands to it.

Citations: `path:line` at Nightscout **v15.0.9** (`c6a0d8e`) or API spec IDs. `id-forms` =
`lib/server/object-id-forms.js`, `srv-dates` = `lib/server/srv-dates.js`.

## Identity

| ID | Behaviour | Why / source |
|---|---|---|
| mig-id-001 | `_id` is kept. An ObjectId (from MongoDB or mongoexport, or a lower-case 24-hex `_id` over the API, mig-api-034) is stored in ADR 0006's ObjectId form (lower-case hex, marked as an ObjectId). Any string `_id` (an upper-case or mixed-case 24-hex string, a UUID, any other text) is stored as exactly that string. | Clients delete and update by `_id` (v1-treatments-050, v1-devicestatus-040), and Nightscout matches a 24-hex id in either form (v1-query-070, `id-forms:76-113`). |
| mig-id-002 | Ids with the **same hex in any case** are one id: an ObjectId and a string, or two strings that differ only in hex case (Nightscout's own edits leave ObjectId/string pairs briefly and then remove the string form, `id-forms:115-128`). The ObjectId document is imported (else the first one read) and the others are skipped and reported as "duplicate id". | One document per id in t1scout; ADR 0006 makes the case-folded id unique, as Nightscout matches 24-hex ids (v1-query-070). |
| mig-id-003 | An `_id` that is neither an ObjectId nor a string (a number, an object, `null`) is skipped and reported (U-mig-6). The note that Nightscout's API drops such ids (`id-forms:46-69`) is wrong for v3: a v3 PUT can store a number `_id` (`generic/create/insert.js:35`, `storage/mongoCollection/modify.js:14`). t1scout still skips the document on import. | Can't be addressed by any client. |
| mig-id-004 | A document without `_id` in a v1 JSON file is skipped and reported: without an id a re-run could not recognise it. Exception: `settings` documents read over the API have no visible `_id` (v3 never returns it, v3-common-050). They are identified by `identifier`, and t1scout gives each one a new ObjectId-form `_id`. | mig-id-010 needs a stable key. |
| mig-id-005 | `identifier` is kept exactly when stored, and **never computed** when absent. Like Nightscout, t1scout then presents the `_id` as the identifier (v3-common-050), so v3 clients keep recognising the document. Computing the UUID of v3-common-052 would make them see a new document. | v3-common-050…052 |
| mig-id-006 | A document's identity in t1scout is (collection, `_id`); for `settings` read over the API it is (collection, `identifier`). Re-runs and sync match on this identity only, never on content fields such as `date` + `type`. | Nightscout's content dedup (v1-entries-052, v1-treatments-027, v3-doc-004) is for uploaders, not for copying a database. |
| mig-id-007 | Two documents of one collection with the same `identifier` (MongoDB doesn't prevent it) are both imported: ADR 0006 doesn't make `identifier` unique. Addressing by identifier picks the one Nightscout's v3 would serve: sort `{identifier:-1, _id:-1}` (largest stored identifier, byte order, absent/null last; then larger `_id`, ObjectId before string), v3-common-051. | v3-common-051 |

## Every collection

| ID | Behaviour | Why / source |
|---|---|---|
| mig-doc-001 | Modelled fields (after [BSON values](sources.md#bson-values) for MongoDB and mongoexport sources) are **cast to their column type**, with their spelling normalised (`"120"` → `120`, dates to UTC ISO with milliseconds). Unknown fields at every level, nested objects and arrays t1scout doesn't model are kept in the Nightscout layer's `extra`. An explicit `null` on a modelled field is stored as absent. Documents are compared as JSON values, so key order is not significant. | Round-trip (#211); ADR 0006 §2 and §5. |
| mig-doc-002 | `srvModified` and `srvCreated` are kept when numeric (first run, mig-id-011), cast to whole milliseconds, and **stay absent when absent**. The fallback values v3 search and read show for such documents are computed on output (v3-common-054), which t1scout reproduces there, not by storing them. A non-numeric stored value is imported **as absent** and reported: a metadata field never costs a health document. | v3-common-053…054, v3-history-004 (documents without `srvModified` are invisible to history, upstream as in t1scout) |
| mig-doc-003 | Soft-deleted documents (`isValid: false`) are imported as soft-deleted: listed by v3 history, hidden from search and v1 reads, 410 on v3 read. The deletion time is the source `srvModified`, else the import time. | v3-common-056, v1-query-090 |
| mig-doc-004 | `subject` and `modifiedBy` (names of Nightscout subjects) are kept verbatim. Migrated tokens keep their subject names ([mig-token-001](access.md#subjects-and-tokens)), so the names still point to the same device. | v3-common-055 |
| mig-doc-005 | Only the spelling of dates and numbers is normalised (mig-doc-001). Nothing is computed: no `utcOffset` added where absent, no treatment duration recomputed (v3-doc-023), no unit conversion (mig-doc-030). | v3-common-060 and v3-doc-073 apply to client writes, not to copying. |
| mig-doc-006 | Read-only documents (`isReadOnly`, `readOnly`, `readonly` = `true`) are imported, updated by re-runs and sync like any other. The read-only rule (v3-doc-070) applies to client writes. | v3-doc-070 |
| mig-doc-007 | After every run, t1scout's server clock continues **above the largest numeric `srvModified` imported**, like Nightscout's clock restore at boot. Later writes therefore always sort after imported documents in v3 history, even when the old server's clock ran ahead. | `srv-dates:35-58`, v3-common-053 |
| mig-doc-008 | Migration writes go through the same storage path as API writes, so the change feed (#133) and realtime clients see them (backlog decision 7, #122). | rt-storage-020 (upstream only v3 writes emit) |

## Per-collection notes

Fields that matter for typed columns, deduplication or clients. Every field not mentioned is cast if modelled and
kept in `extra` otherwise (mig-doc-001).

| ID | Collection | Notes | Source |
|---|---|---|---|
| mig-doc-010 | entries | `date` is usually epoch ms but is stored unnormalised by v1 and may be a string. `date`, `dateString`, `sysTime`, `utcOffset`, `type` (`sgv`, `mbg`, `cal`, …), `sgv`/`mbg` in mg/dL, `direction`, `noise`, `device` are cast to ADR 0006's columns (an unknown `type` or `direction` is kept as text). A document with a modelled field that can't be cast is **skipped**; the run goes on, and the report gives collection, `_id`, field and reason, never the value ([mig-rep-013](report.md#contents)). This applies to every collection except food, whose uncastable typed fields are dropped and reported per field ([mig-doc-014](#per-collection-notes)). An entry whose `date` is absent, `null`, `""` or `0` is skipped as a missing field: no time is made up, and `dateString` is not used instead (a v1 upload may do that, KD-20). The same values in `dateString` and `sysTime` are stored as absent. An entry whose unknown fields exceed the `extra` caps (ADR 0006 §7) is skipped and reported. | v1 entries "Stored document", v1-entries-052, v1-entries-054 |
| mig-doc-011 | treatments | `created_at`, `eventType`, `carbs`, `insulin` (possibly strings), `glucose` with `glucoseType` and `units`, `duration`/`durationInMilliseconds`, `enteredBy`, `notes`, the client ids used for dedup (`syncIdentifier`, `id`, `uuid`, `NSCLIENT_ID`) and pump ids (`pumpId`, `pumpSerial`, `pumpType`) are kept. A numeric client id is kept as its JSON text in the typed column, with the matching bit set in `client_ids_numeric`, so fallback matching stays type-sensitive. Losing a client id would make the uploader's next upsert create a duplicate. | v1-treatments-006, v1-treatments-027 |
| mig-doc-012 | devicestatus | Nested `openaps`, `loop`, `pump`, `uploader` objects go to ADR 0006's child rows, with what they don't model in their own `extra`; other objects (`xdripjs`, …) are kept in `extra`; `created_at` and `device` are the v3 dedup fields. | v1-devicestatus-024, v3-doc-004 |
| mig-doc-013 | profile | `defaultProfile`, `startDate`, `created_at`, `mills`, and `store` with one entry per named profile, each with its own `units` and its targets, sensitivities and ratios **in those units**. Not converted (mig-doc-030). | v1-profile-001…008 |
| mig-doc-014 | food | `hidden`, `hideafteruse`, `position` may be strings or booleans/numbers; they are cast to boolean and integer. Numeric fields (`portion`, `carbs`, `fat`, `protein`, `energy`, `gi`) are cast to REAL. On import, a value that can't be cast is stored as absent and reported per field (mig-doc-002 / mig-rep-013); the document is still imported. API writes still answer 400 (KD-78). `"99999"` on `position` casts to 99999. `"3.5"` and `"3abc"` on `position` are dropped (Nightscout `parseInt` would read 3). Without `created_at`, `occurred_at` is taken from `date`; a document with neither is skipped and reported (KD-78; `occurred_at` NOT NULL). | v1-food-005 |
| mig-doc-015 | activity | No server dates: the pinned server never stamps `srvModified`/`srvCreated` on activity (`lib/server/activity.js:21-55`, `srv-dates:3-5`). The first run keeps them absent; later t1scout writes stamp its own change cursor, but the API never shows `srvModified`/`srvCreated` for activity. Ordered by `created_at`. Only API v1 serves it, behind a legacy flag in t1scout (ADR 0002 amendment). | `lib/server/activity.js:21-55,160-163` |
| mig-doc-016 | settings | Documents apps keep through API v3 (AAPS `aaps`, `aaps-state`, …), stored **unsanitised** upstream and kept so. No fallback date: `srvModified` is the only date (v3-history-022). Target: t1scout's app-settings (ADR 0005 §1), not site settings. The content lives in `extra`, so ADR 0006's `extra` caps for `settings` apply; a document over them is skipped and reported. Source `identifier`: absent or JSON `null` → SQL NULL; a string, including `""`, is stored as sent (mig-id-005; never computed); a number, boolean, object or array skips the document and reports the reason, never the value (mig-doc-010). | v3-common-013, `lib/api3/generic/setup.js:82-88` |
| mig-doc-030 | treatments, profile | Glucose values entered in mmol/L (treatment `glucose` with `units: "mmol"`, a profile `store` entry with `units: "mmol"`) are **not converted**: they are stored in their own unit and converted where t1scout reads them (ADR 0006 §5). Backlog decision 2 (#122, glucose stored in mg/dL only) applies to entries and t1scout's own fields ([README, decision 3](README.md#decisions-for-the-maintainer)). A value **without** `units` is pinned on import to the **source site's display units**, read from its status or settings; if the source doesn't reveal them, the owner picks them on the migration screen. The output still omits `units`. | v1-status-032 (units spellings vary) |

## Idempotency and re-runs

| ID | Behaviour | Why / source |
|---|---|---|
| mig-id-010 | For every document it writes, migration keeps the document's identity (mig-id-006), a **fingerprint** of the source document as read, the source's `srvModified`, and the `srvModified` it wrote. These records are bookkeeping, kept with the import, and hold no document values. | #203 (importing twice changes nothing) |
| mig-id-011 | The **first run** from a source writes every document with its source `srvModified` and `srvCreated` verbatim (mig-doc-002). A resumed first run (mig-run-004) is still the first run. | AAPS keeps its history cursor (v3-history-011) when it switches URL: nothing is downloaded twice and nothing is skipped. |
| mig-id-012 | Every **later** write by migration (a re-run or a sync round) that inserts or changes a document gives it a **new `srvModified` from t1scout's clock** and keeps the source `srvCreated` (absent stays absent). | A v3 history client already reading t1scout has a cursor past every earlier `srvModified`. A document arriving later with its old source value would sort before the cursor and never reach it. Decision 1 in the [README](README.md#decisions-for-the-maintainer). |
| mig-id-013 | A source document whose fingerprint equals the recorded one is **unchanged**: no write, no new `srvModified`, no change-feed event. Running the same import twice therefore changes nothing the second time. | #203 acceptance criterion |
| mig-id-014 | A changed source document **replaces** the stored one whole (fields removed at the source are removed), like a v3 replace (v3-doc-022), with mig-id-012's dates. | Mirrors the source exactly. |
| mig-id-015 | Migration never overwrites a document **it did not write** (one that a client uploaded to t1scout directly), nor one **changed in t1scout since** migration wrote it (its `srvModified` differs from the recorded one). Both are skipped and reported as conflicts; the t1scout version stays. | Clients that already moved to t1scout win over the old site. Decision 6. |
| mig-id-016 | Documents in t1scout that migration wrote and that are missing from the source are handled as deletions only by sync and cutover ([mig-sync-020](sync.md#deletions)), never by an ordinary re-run, which only reports them. | Hard deletes need care: health data. |

## Unknowns

- U-mig-6 (answered by ADR 0006 §2): an ObjectId is stored as lower-case hex marked as an ObjectId, any string
  `_id` as sent; non-string ids are not stored (mig-id-003 unchanged).
- U-mig-7 (answered by ADR 0006 §2): `identifier` is not unique; addressing by identifier uses the v3-common-051
  order (mig-id-007).
- U-mig-8: Whether any client depends on `srvCreated` being absent rather than equal to `srvModified` on
  documents written before server dates existed. mig-doc-002 keeps it absent, which is what the old site showed
  in history.
