# Migration sources

The three ways to read an existing Nightscout site: over its **API**, from **JSON export** files, or from its
**MongoDB** database. What each source yields is then mapped the same way ([documents.md](documents.md),
[access.md](access.md)).

Citations: `path:line` in `nightscout/cgm-remote-monitor` at **v15.0.9** (`c6a0d8e`), or behaviour IDs from the
API specs ([v1](../api/v1/), [v3](../api/v3/README.md), [auth](../api/auth.md)). Abbreviations:
`auth/storage` = `lib/authorization/storage.js`, `auth/endpoints` = `lib/authorization/endpoints.js`,
`id-forms` = `lib/server/object-id-forms.js`.

## What every source reads

Nightscout keeps its data in these MongoDB collections. The names are configurable, and the defaults are those
of `lib/server/env.js:154-162`.

| Collection | Default storage name | Setting | t1scout target |
|---|---|---|---|
| entries | `entries` | `ENTRIES_COLLECTION` or `MONGO_COLLECTION` | entries |
| treatments | `treatments` | `MONGO_TREATMENTS_COLLECTION` | treatments |
| devicestatus | `devicestatus` | `MONGO_DEVICESTATUS_COLLECTION` | devicestatus |
| profile | `profile` | `MONGO_PROFILE_COLLECTION` | profile |
| food | `food` | `MONGO_FOOD_COLLECTION` | food |
| activity | `activity` | `MONGO_ACTIVITY_COLLECTION` | activity |
| settings (API v3 app documents, e.g. AAPS) | `settings` | `MONGO_SETTINGS_COLLECTION` | app-settings (ADR 0005 §1) |
| roles | `auth_roles` | `MONGO_AUTHENTICATION_COLLECTIONS_PREFIX` (default `auth_`) | roles ([access.md](access.md#roles)) |
| subjects | `auth_subjects` | as above | tokens ([access.md](access.md#subjects-and-tokens)) |

Site settings (units, thresholds, title, default roles) are **not** in the database: the pinned server reads them
from the environment (`lib/settings.js`), and the `settings` collection is only used by API v3
(`lib/api3/generic/setup.js:82-88`) and the server clock (`lib/server/srv-dates.js:36`). They come from
`GET /api/v1/status.json` or from the owner ([access.md](access.md#site-settings)).

## Common to every source

| ID | Behaviour | Why / source |
|---|---|---|
| mig-src-001 | Before reading any data, the run checks that the source is reachable, is a Nightscout site, database or export it can read, and that the credential works. A failure stops the run with one of these causes: unreachable, not a Nightscout source, wrong credential, credential without the needed permission, unsupported format. No data is read or written. | #204 (credential checked first with a clear error) |
| mig-src-002 | Only the collections in the table above are read. Other collections in the database or files in an export are ignored and listed in the report by name. | Everything else is Nightscout internals or third-party data. |
| mig-src-003 | Nothing is ever written to the source: no inserts, updates, deletes, index creation, subjects or roles, over any source. | [Principle 1](README.md#principles) |
| mig-src-004 | A source document larger or deeper than t1scout accepts on API writes ([ADR 0006 §7](../adr/0006-storage-schema.md#7-caps): depth 32, 10 240 objects, 51 200 properties per document, and the `extra` caps) is skipped and reported with its collection and `_id` (or line number), never with its content. Nightscout's own limits are 10 240 objects, 51 200 properties, depth 1024 (v1-query-102). | A crafted export must not exhaust memory. |
| mig-src-005 | Strings are not passed through an HTML sanitiser again: Nightscout already sanitised what it stored (v1-query-102, v3-common-013 except `settings`), and a second pass would change documents. t1scout's UI never renders document strings as HTML. | Verbatim round-trip; XSS is handled at output. |
| mig-src-006 | Source credentials (API secret, access token, MongoDB URL) are held in memory for the run only. The one exception is the API credential kept for continuous sync ([mig-sync-003](sync.md#continuous-sync)). | auth spec D2; #206 |
| mig-src-007 | A source whose Nightscout version differs from the pinned v15.0.9 is imported, and the report marks the run "version not tested". Records written by versions before server dates were stamped have no `srvModified`; [mig-doc-002](documents.md#every-collection) covers that. | `lib/server/srv-dates.js:3-21` |

## Nightscout API

The owner gives the site URL and the **API secret**, and optionally an **access token** of a subject with the
`admin` role.

| ID | Behaviour | Why / source |
|---|---|---|
| mig-api-001 | The URL must be `https://`. Plain `http://` is accepted only for a loopback or private-network address, after a warning that the secret crosses the network unencrypted. | The API secret is sent with every request. |
| mig-api-002 | The secret is sent only as the SHA-1 hex digest in the `api-secret` header, never in the query string (`?secret=` ends up in proxy logs). | auth-secret-006, auth-secret-007 |
| mig-api-003 | The credential check is `GET /api/v1/verifyauth` with that header: `isAdmin: true` means the secret is right. Anything else stops the run as "wrong credential" (mig-src-001). The check is made once per run, because a failure makes Nightscout delay every later request from this address (auth-throttle-001…002). | auth-v1-010…012 |
| mig-api-004 | `GET /api/v1/status.json` gives the version (mig-src-007), the site settings and the default roles ([mig-set-001](access.md#site-settings)), and `deNormalizeDates` (mig-api-031). `apiEnabled: false` stops the run: without a configured secret the site has no write routes and no tokens to migrate. | v1-status-012, v1-status-014, v1-status-016 |
| mig-api-010 | Data collections are read through API v1 JSON (`/api/v1/entries.json`, `treatments.json`, `devicestatus.json`, `profile.json`, `food.json`, `activity.json`), which returns stored documents with `_id` as a hex string (v1-entries-022). Reads of collections with a default 4-day window name a date or `_id` constraint so the window does not apply (v1-query-060, v1-query-072; `profile.json` and `food.json` have none, v1-profile-001, v1-food-001), and a second pass with `find[isValid]=false` reads soft-deleted documents (v1-query-090). | v1 specs |
| mig-api-011 | Pages hold at most 1000 documents. The paging cursor must neither skip nor repeat documents with equal dates; documents that a date filter cannot reach are U-mig-1. | v3 uses the same page limit (`API3_MAX_LIMIT`). |
| mig-api-012 | Roles and subjects are read with `GET /api/v2/authorization/roles` and `GET /api/v2/authorization/subjects`. The roles answer mixes stored roles with built-in roles that no stored role overrides; a role **without `_id`** is built-in (`auth/storage:231-239,264-269`). | auth-v2-003, auth-v2-006, `auth/endpoints:48-56,88-90` |
| mig-api-013 | The `accessToken` values that `GET /subjects` serves are compared with the tokens migration derives ([mig-token-010](access.md#subjects-and-tokens)), and otherwise dropped. | auth-v2-003 |
| mig-api-020 | With an **admin access token** as well, the run is **Exact**: it exchanges the token for a JWT (`GET /api/v2/authorization/request/{token}`, auth-jwt-001) and reads every collection through API v3 `history` as well (stored documents, soft-deleted included, v3-history-005, v3-history-010). Each v3 document is joined to its v1 copy by `identifier` (v1 `identifier`, else v1 `_id`; v3-common-050). The document body comes from v3 and the `_id` from v1. The wizard can offer the token of an existing subject with `admin`, which `GET /subjects` serves, and names that subject. It never creates one (mig-src-003). | Closes the gaps in mig-api-030…035. |
| mig-api-021 | The `settings` collection is read only in the mode of mig-api-020 (v3 search and history need `api:settings:admin`, v3-history-001). Without it the collection is skipped and the report says so. | v3-history-001 |
| mig-api-022 | v3 documents that have no stored `srvModified` don't appear in `history` (v3-history-004). They are read from v3 search, where `srvModified`/`srvCreated` are **filled in from the fallback date in the response only** (v3-common-054). Migration keeps them only if the v1 copy has them too. | `lib/api3/generic/collection.js:107-130` |

### What the API cannot show

At the **API** fidelity level (secret only), these differences from the stored documents remain. Each is
counted in the report ([mig-rep-012](report.md#contents)).

| ID | Loss | Source |
|---|---|---|
| mig-api-030 | Treatments: `carbs` and `insulin` are shown through `Number()`. An absent value arrives as `null` and a string `"20"` as `20`; both are imported as shown. | v1-treatments-007, `lib/api/treatments/index.js:40-42` |
| mig-api-031 | With `deNormalizeDates` on, treatments and devicestatus show `created_at` in local time and no `utcOffset`. They are imported as shown. | v1-treatments-008, v1-devicestatus-005 |
| mig-api-032 | Soft-deleted profiles and food are hidden from every v1 read and are not imported. | v1-profile-008, `lib/server/food.js:163-168` |
| mig-api-033 | The v3 `settings` collection is not imported (mig-api-021). | v3-history-001 |
| mig-api-034 | A lower-case 24-hex `_id` may be an ObjectId or a string; v1 shows both alike. It is imported as an ObjectId. No client can tell the difference, because every read by id matches both forms. This holds for mig-api-020 too. | v1-query-070, v3-common-051 |
| mig-api-035 | Subjects arrive without `created_at`, which `GET /subjects` does not serve. | `auth/endpoints:48-56` |

## JSON export

Files the owner uploads in the wizard, or places on the host for a command-line import.

| ID | Behaviour | Why / source |
|---|---|---|
| mig-export-001 | **mongoexport output**, Exact level: MongoDB Extended JSON v2, relaxed or canonical, one document per line or one array (`--jsonArray`), one file per collection. Values map as in [BSON values](#bson-values). Nightscout itself reads mongoexport's `{"$oid": …}` back as an ObjectId. | `id-forms:57-63` |
| mig-export-002 | **v1 JSON**: a JSON array as `/api/v1/<collection>.json` serves it (e.g. a saved download). API level: the losses of mig-api-030…035 apply, and soft-deleted documents are present only if the file was saved with `find[isValid]=false`. | v1-entries-022 |
| mig-export-003 | Files are matched to collections by file name (the storage names in [the table](#what-every-source-reads), with or without `.json`/`.jsonl`). The owner confirms or changes each match, and may set the collection names the site was configured with. Unmatched files are ignored and listed (mig-src-002). | Names are configurable (`lib/server/env.js:154-162`). |
| mig-export-004 | Files are read as streams, a document at a time, never loaded whole. A line or array element that is not valid JSON, or not an object, is skipped and reported by file and position (never content). A file where no document parses is refused before anything is written. | #205 (large files) |
| mig-export-005 | Uploaded files are kept in the data directory with owner-only permissions until the run ends or is cancelled, then deleted. | Health data at rest. |
| mig-export-006 | Exports have no site settings or default roles. The wizard asks for them, or reads `status.json` if the owner also gives the site URL ([mig-set-002](access.md#site-settings)). | No settings in the database (above). |

## MongoDB URL

| ID | Behaviour | Why / source |
|---|---|---|
| mig-mongo-001 | Accepts `mongodb://` and `mongodb+srv://` URLs. The database is the one named in the URL path, as Nightscout uses it; without one, the owner picks from the databases the user may read. | `lib/server/env.js:154` (`MONGODB_URI` and its aliases) |
| mig-mongo-002 | Only listing collections and reading with cursors. The wizard recommends a database user with the read-only role and says the import never needs more. | mig-src-003 |
| mig-mongo-003 | The URL (which holds the database password) is never stored, logged, shown back, written to the report or the audit log, or put into an error message. Driver errors are reduced to a cause (unreachable, authentication failed, TLS failed, database not found, not authorised). | #206 |
| mig-mongo-004 | TLS follows the URL (`mongodb+srv` implies it). A connection without TLS to a host outside loopback and private networks needs the owner's confirmation after a warning. | Credentials and health data cross the network. |
| mig-mongo-005 | The wizard lists the collections found and proposes the mapping to the table above (default names, `auth_` prefix). The owner confirms it or adjusts it to the site's settings. | `lib/server/env.js:155-162` |
| mig-mongo-006 | Each collection is read in `_id` order with the last `_id` as checkpoint (mig-run-004). Values map as in [BSON values](#bson-values). | Stable cursor over mixed `_id` types. |
| mig-mongo-007 | Site settings and default roles come from `status.json` if the site is reachable, otherwise from the owner (mig-export-006). | Settings live in the environment. |

## BSON values

How values from the MongoDB and mongoexport sources are stored: as the pinned server's v1 JSON would show them,
so both sources give what a client saw.

| ID | BSON type (Extended JSON) | Stored as |
|---|---|---|
| mig-export-010 | ObjectId (`$oid`) as `_id` | the ObjectId form of `_id` ([mig-id-001](documents.md#identity)) |
| mig-export-011 | ObjectId anywhere else | its 24-hex lower-case string |
| mig-export-012 | Date (`$date`) | string `YYYY-MM-DDTHH:mm:ss.SSSZ` (UTC), as JavaScript `JSON.stringify` writes a `Date` |
| mig-export-013 | Int32, Int64 within ±(2⁵³−1), Double (`$numberInt`, `$numberLong`, `$numberDouble`, plain numbers) | number |
| mig-export-014 | Double `NaN`, `Infinity`, `-Infinity` | `null`, as `JSON.stringify` writes them |
| mig-export-015 | String, Boolean, Null, Array, embedded document | the same |
| mig-export-016 | Int64 outside ±(2⁵³−1), Decimal128, Binary, Regular expression, Timestamp, MinKey/MaxKey, JavaScript code, DBPointer, Symbol, Undefined | the document is skipped and reported with the type name (U-mig-2) |

## Unknowns

- U-mig-1: Over API v1, entries are filtered on a numeric `date` and treatments/devicestatus on a `created_at`
  string (v1-query-060, v1-entries-006). An entry stored with a string `date`, or a treatment without
  `created_at`, may be reachable by no date filter. Can a constraint on `_id` alone (which skips the window,
  v1-query-072) page through a whole collection, given that `sort` values are passed through as strings
  (v1-query-080)? Settle by a case against the pinned container. Until then, the report counts documents seen in
  v3 but not in v1 (mig-api-020).
- U-mig-2: The mapping in mig-export-012…016 follows JavaScript `JSON.stringify` and the MongoDB Node driver's
  defaults. Confirm by a case that the pinned container's v1 JSON shows the same for each BSON type, and decide
  whether to support any of the types skipped in mig-export-016.
- U-mig-3: Should `mongodump` output (BSON plus `.metadata.json`, possibly `--gzip` or `--archive`) and compressed
  JSON files be accepted? Proposed: not in the first version; the wizard explains how to run `mongoexport`.
- U-mig-4: A v1 JSON array and a relaxed mongoexport `--jsonArray` file look alike when no value needs Extended
  JSON. Proposed: if any `_id` is `{"$oid": …}` the file is mongoexport, otherwise the owner chooses, and the default
  is v1 JSON (the lower fidelity level, so nothing is claimed that wasn't checked).
- U-mig-5: Which MongoDB server versions to support (Nightscout hosting commonly runs on managed shared tiers), and
  whether those tiers limit cursor lifetime or listing collections for read-only users.
