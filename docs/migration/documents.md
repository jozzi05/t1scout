# Documents: field mapping, identity and re-runs

How documents from the data collections (entries, treatments, devicestatus, profile, food, activity, settings)
are written into t1scout. Roles and subjects are in [access.md](access.md). The storage schema itself (typed
columns plus the whole document as JSON) is ADR 0006 (#125). This file says what migration hands to it.

Citations: `path:line` at Nightscout **v15.0.9** (`c6a0d8e`) or API spec IDs. `id-forms` =
`lib/server/object-id-forms.js`, `srv-dates` = `lib/server/srv-dates.js`.

## Identity

| ID | Behaviour | Why / source |
|---|---|---|
| mig-id-001 | `_id` is kept. An ObjectId (from MongoDB or mongoexport, or a lower-case 24-hex `_id` over the API, mig-api-034) is stored in ADR 0006's ObjectId form. Any string `_id` (an upper-case or mixed-case 24-hex string, a UUID, any other text) is stored as exactly that string. | Clients delete and update by `_id` (v1-treatments-050, v1-devicestatus-040), and Nightscout matches a 24-hex id in either form (v1-query-070, `id-forms:76-113`). |
| mig-id-002 | When one collection holds the same id as an ObjectId **and** as a string (Nightscout's own edits leave such pairs briefly and then remove the string form, `id-forms:115-128`), the ObjectId document is imported and the string one is skipped and reported as "duplicate id". | Nightscout removes the string twin itself (`id-forms:115-128`); importing it would resurrect a transient duplicate. |
| mig-id-003 | An `_id` that is neither an ObjectId nor a string (a number, an object, `null`), or an empty/blank `_id` or `_id`/`identifier` exceeding 256 bytes, is skipped and reported ([ADR 0006](../adr/0006-storage-schema.md#1-one-strict-table-per-collection), [mig-rep-012](report.md#contents)). Non-string, non-ObjectId `_id`s can only come from writes outside Nightscout's API (`id-forms:46-69`). | Can't be addressed by any client; ADR 0006 256-byte cap. |
| mig-id-004 | A document without `_id` in a v1 JSON file is skipped and reported: without an id a re-run could not recognise it. Exception: `settings` documents read over the API have no visible `_id` (v3 never returns it, v3-common-050). They are identified by `identifier`, and t1scout gives each one a new ObjectId-form `_id`. | mig-id-010 needs a stable key. |
| mig-id-005 | `identifier` is kept exactly when stored, and **never computed** when absent. Like Nightscout, t1scout then presents the `_id` as the identifier (v3-common-050), so v3 clients keep recognising the document. Computing the UUID of v3-common-052 would make them see a new document. | v3-common-050…052 |
| mig-id-006 | A document's identity in t1scout is (collection, `_id`); for `settings` read over the API it is (collection, `identifier`). Re-runs and sync match on this identity only, never on content fields such as `date` + `type`. | Nightscout's content dedup (v1-entries-052, v1-treatments-027, v3-doc-004) is for uploaders, not for copying a database. |
| mig-id-007 | Two documents of one collection with the same `identifier` (MongoDB doesn't prevent it): both are imported. [ADR 0006](../adr/0006-storage-schema.md#1-one-strict-table-per-collection) uses a plain (non-unique) index on `identifier`, and readers pick the winner in v3-common-051 order (the one that stores an `identifier`, then the larger `_id`, ObjectId before string). | v3-common-051; ADR 0006 (resolves U-mig-7) |

## Every collection

| ID | Behaviour | Why / source |
|---|---|---|
| mig-doc-001 | The document is stored with **every field as received** (after [BSON values](sources.md#bson-values) for MongoDB and mongoexport sources), including fields t1scout doesn't know, nested objects, arrays and `null`s. Documents are compared as JSON values, so key order is not significant. | Round-trip (#211); ADR 0006 keeps the whole document. |
| mig-doc-002 | `srvModified` and `srvCreated` are kept verbatim when stored (first run, mig-id-011), and **stay absent when absent**. The fallback values v3 search and read show for such documents are computed on output (v3-common-054), which t1scout reproduces there, not by storing them. A non-numeric stored value is kept as it is. | v3-common-053…054, v3-history-004 (documents without `srvModified` are invisible to history, upstream as in t1scout) |
| mig-doc-003 | Soft-deleted documents (`isValid: false`) are imported as soft-deleted: listed by v3 history, hidden from search and v1 reads, 410 on v3 read. | v3-common-056, v1-query-090 |
| mig-doc-004 | `subject` and `modifiedBy` (names of Nightscout subjects) are kept verbatim. Migrated tokens keep their subject names ([mig-token-001](access.md#subjects-and-tokens)), so the names still point to the same device. | v3-common-055 |
| mig-doc-005 | Nothing is normalised or computed: no date normalisation (an entry's string `date` or a `created_at` without milliseconds stays as stored), no `utcOffset` added, no treatment duration recomputed (v3-doc-023), no unit conversion. | v3-common-060 and v3-doc-073 apply to client writes, not to copying. |
| mig-doc-006 | Read-only documents (`isReadOnly`, `readOnly`, `readonly` = `true`) are imported, updated by re-runs and sync like any other. The read-only rule (v3-doc-070) applies to client writes. | v3-doc-070 |
| mig-doc-007 | After every run, t1scout's server clock continues **above the largest numeric `srvModified` imported**, like Nightscout's clock restore at boot. Later writes therefore always sort after imported documents in v3 history, even when the old server's clock ran ahead. | `srv-dates:35-58`, v3-common-053 |
| mig-doc-008 | Migration writes go through the same storage path as API writes, so the change feed (#133) and realtime clients see them (backlog decision 7, #122). | rt-storage-020 (upstream only v3 writes emit) |

## Per-collection notes

Fields that matter for typed columns, deduplication or clients. Every field not mentioned is kept as received
(mig-doc-001).

| ID | Collection | Notes | Source |
|---|---|---|---|
| mig-doc-010 | entries | `date` is usually epoch ms but is stored unnormalised by v1 and may be a string. `dateString`, `sysTime`, `utcOffset`, `type` (`sgv`, `mbg`, `cal`, …), `sgv`/`mbg` in mg/dL, `direction`, `noise`, `device` are kept as stored. ADR 0006 derives the typed columns; a value it can't parse doesn't stop the import (it is counted in the report, [mig-rep-013](report.md#contents)). | v1 entries "Stored document", v1-entries-052, v1-entries-054 |
| mig-doc-011 | treatments | `created_at`, `eventType`, `carbs`, `insulin` (possibly strings), `glucose` with `glucoseType` and `units`, `duration`/`durationInMilliseconds`, `enteredBy`, `notes`, the client ids used for dedup (`syncIdentifier`, `id`, `uuid`, `NSCLIENT_ID`) and pump ids (`pumpId`, `pumpSerial`, `pumpType`) are kept. Losing a client id would make the uploader's next upsert create a duplicate. | v1-treatments-006, v1-treatments-027 |
| mig-doc-012 | devicestatus | Kept as stored, nested `openaps`, `loop`, `pump`, `uploader`, `xdripjs` objects included; `created_at` and `device` are the v3 dedup fields. | v1-devicestatus-024, v3-doc-004 |
| mig-doc-013 | profile | `defaultProfile`, `startDate`, `created_at`, `mills`, and `store` with one entry per named profile, each with its own `units` and its targets, sensitivities and ratios **in those units**. Kept verbatim (mig-doc-030). | v1-profile-001…008 |
| mig-doc-014 | food | `hidden`, `hideafteruse`, `position` may be strings or booleans/numbers and are kept as stored. | v1-food-005 |
| mig-doc-015 | activity | No server dates: the pinned server never stamps `srvModified`/`srvCreated` on activity (`lib/server/activity.js:21-55`, `srv-dates:3-5`). Ordered by `created_at`. Only API v1 serves it, behind a legacy flag in t1scout (ADR 0002 amendment). | `lib/server/activity.js:21-55,160-163` |
| mig-doc-016 | settings | Documents apps keep through API v3 (AAPS `aaps`, `aaps-state`, …), stored **unsanitised** upstream and kept so. No fallback date: `srvModified` is the only date (v3-history-022). Target: t1scout's app-settings (ADR 0005 §1), not site settings. | v3-common-013, `lib/api3/generic/setup.js:82-88` |
| mig-doc-030 | treatments, profile | Glucose values entered in mmol/L (treatment `glucose` with `units: "mmol"`, a profile `store` entry with `units: "mmol"`) are **not converted**. Backlog decision 2 (#122, glucose stored in mg/dL only) is read as applying to entries and t1scout's own fields; these documents are converted where t1scout reads them, using their own `units`. **Needs confirmation** ([README, decision 3](README.md#decisions-for-the-maintainer)). | v1-status-032 (units spellings vary) |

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

- U-mig-6 (**answered by [ADR 0006](../adr/0006-storage-schema.md#1-one-strict-table-per-collection)**): `_id` is
  stored as `(id TEXT, id_kind INTEGER)` with `UNIQUE (id, id_kind)` (`0` = ObjectId as 24 lower-case hex, `1` =
  verbatim string), so both forms round-trip as distinct ids. Non-string, non-ObjectId `_id`s (and empty/blank
  or > 256-byte ids) are not stored (`mig-id-003` skips and reports them).
- U-mig-7 (**answered by [ADR 0006](../adr/0006-storage-schema.md#1-one-strict-table-per-collection)**):
  `identifier` has a plain (non-unique) index, so duplicate `identifier` values in one collection are allowed and
  all are imported (`mig-id-007`); readers resolve ties in `v3-common-051` order.
- U-mig-8: Whether any client depends on `srvCreated` being absent rather than equal to `srvModified` on
  documents written before server dates existed. mig-doc-002 keeps it absent, which is what the old site showed
  in history.
