# API v3: document operations (create, read, update, patch, delete)

`POST /api/v3/{col}`, `GET|PUT|PATCH|DELETE /api/v3/{col}/{identifier}`. Shared rules (identifier,
`srvModified`/`srvCreated`, date normalisation, validation, auth, errors) are in
[conventions.md](conventions.md).

Citations: `path:line` at Nightscout **v15.0.9** (`c6a0d8e`); paths without `lib/` are relative to `lib/api3/`.
Abbreviations: `create/` = `lib/api3/generic/create/`, `read/`, `update/`, `patch/`, `delete/` likewise;
`utils.js` = `lib/api3/storage/mongoCollection/utils.js`, `modify.js` = `…/mongoCollection/modify.js`.

## Create (`POST /{col}`)

| ID | Behaviour | Source |
|---|---|---|
| v3-doc-001 | Body: **one** JSON object; missing or `{}` → 400 `Bad or missing request body` (checked before permissions). A non-empty array passes that check, gets no date and fails with 400 `Bad or missing date field`: there is no batch create. | `create/operation.js:21-23,35-41` |
| v3-doc-002 | Permission pre-check: neither `create` nor `update` → 403 `Missing permission api:{col}:create`. | `create/operation.js:29-33` |
| v3-doc-003 | Then, in order: sanitise strings (v3-common-013), normalise dates (v3-common-060), compute a missing identifier (v3-common-052), validate `identifier`, `date`, `utcOffset`, `app` (v3-common-063), look for an existing document, then **replace** it (dedup) or **insert**. | `create/operation.js:35-56` |
| v3-doc-004 | The existing document is the first (v3-common-051 order) that matches any of: (a) `identifier` = the posted identifier; (b) no `identifier` field and `_id` = the posted identifier (24-hex: either form; other strings: exactly); (c) **fallback dedup**, only when `API3_DEDUP_FALLBACK_ENABLED` and the posted document has all the collection's fallback fields: no `identifier` field and each fallback field equal (literal `$eq`) to the posted value. Fallback fields: `devicestatus` `created_at`+`device`; `entries` `date`+`type`; `food` `created_at`; `profile` `created_at`; `treatments` `created_at`+`eventType`; `settings` none. | `storage/mongoCollection/utils.js:171-217`, `generic/setup.js:44,54,68,78,86,95`, `generic/collection.js:31`, `storage/mongoCollection/find.js:71-80` |
| v3-doc-005 | Fallback dedup compares the **normalised** values: `date` in epoch ms, `created_at` in UTC ISO with milliseconds (v3-common-060). A v1 record matches only when its stored value is equal in type and spelling. t1scout compares food and treatments `created_at` as an instant (KD-79). | `create/operation.js:36,43`, `utils.js:194-203` |

### Insert

| ID | Behaviour | Source |
|---|---|---|
| v3-doc-010 | Demands `api:{col}:create` (a caller with only `update` gets 403 `Missing permission api:{col}:create`), validates again, sets `srvModified` = `srvCreated` and `subject`, stores the document. | `create/insert.js:20-35` |
| v3-doc-011 | The document is stored **as sent** apart from the server fields: unknown fields are kept, including a body `token` or `secret` (t1scout drops both, KD-97), and a client `_id` is stored as given; a 24-hex string `_id` stays a **string** (v1 would turn it into an ObjectId). The `_id` is not returned and does not address the document; `identifier` does. KD-62: t1scout answers 400 when a settings PUT body `_id` is not a non-empty string of at most 1 024 characters (`_id: null` is treated as absent and gets a generated ObjectId). | `create/insert.js:35`, `modify.js:12-22`, `storage/mongoCollection/index.js:37` |
| v3-doc-012 | Response **201** `{"status":201,"identifier":"<id>","lastModified":<srvModified>}`, headers `Last-Modified: <HTTP date of srvModified>` and `Location: /api/v3/{col}/<identifier>`. | `create/insert.js:40-48`, `shared/operationTools.js:10-26` |
| v3-doc-013 | A client `_id` that is already used by another document makes MongoDB refuse the insert → 500 `Database error` (MongoDB duplicate-key behaviour, see U-doc-1). | `create/operation.js:71-75` |

### Deduplication (POST onto an existing document)

| ID | Behaviour | Source |
|---|---|---|
| v3-doc-020 | Demands `api:{col}:update`: a caller with only `create` gets **403** `Missing permission api:{col}:update` when the document already exists. | `update/replace.js:24` |
| v3-doc-021 | Validates as a replacement ([immutable fields](#immutable-fields)), except that `identifier` may differ. A soft-deleted stored document skips the immutable check. | `update/replace.js:26`, `update/validate.js:79-93` |
| v3-doc-022 | The stored document is **replaced** by the posted one: fields not sent are dropped; the stored `_id` and `srvCreated` are kept; `isValid` is not carried over, so re-posting a soft-deleted document **restores** it. The stored `identifier` (or the `_id`-derived one) is replaced by the posted identifier. | `update/replace.js:31-41`, `modify.js:53-59` |
| v3-doc-023 | Treatment duration fields are recomputed on every replace, in all collections: from `endmills` or `durationInMilliseconds` or `duration` (minutes), `durationInMilliseconds` and `duration` are rewritten; insert does not do this. | `update/replace.js:39`, `lib/treatmentDuration.js:40-68` |
| v3-doc-024 | Response **200** `{"status":200,"lastModified":<ms>,"identifier":"<posted>","isDeduplication":true}` plus `"deduplicatedIdentifier":"<stored identifier>"` when the stored identifier differs; headers `Last-Modified` and `Location: /api/v3/{col}/<posted identifier>`. | `update/replace.js:46-60` |

## Read (`GET /{col}/{identifier}`)

| ID | Behaviour | Source |
|---|---|---|
| v3-doc-030 | Permission `api:{col}:read`, including `settings` (search and history on settings need `admin`). | `read/operation.js:18` |
| v3-doc-031 | Unknown identifier → **404** `{"status":404}`; soft-deleted → **410** `{"status":410}` (no `message`). | `read/operation.js:28-35`, `shared/operationTools.js:10-26` |
| v3-doc-032 | **200** `{"status":200,"result":{…}}` (or CSV/XML) with `identifier` and back-filled `srvModified`/`srvCreated`; `fields` works as in search (v3-search-052). | `read/operation.js:20-23,38,50-53` |
| v3-doc-033 | `Last-Modified` = `srvModified` (or its fallback) as an HTTP date; no header when neither exists (`settings` without `srvModified`). (KD-84) | `read/operation.js:38-40` |
| v3-doc-034 | `If-Modified-Since`: when `srvModified` and the header, both truncated to whole seconds, satisfy `srvModified ≤ header` → **304** with an empty body. An unparsable header never matches. t1scout RFC 2822 parse follows KD-5 and KD-75; an unparsable header still never matches. | `read/operation.js:42-47`, `shared/dateTools.js:13-17` |

## Update (`PUT /{col}/{identifier}`)

| ID | Behaviour | Source |
|---|---|---|
| v3-doc-040 | Body check (400) and permission pre-check: neither `create` nor `update` → 403 `Missing permission api:{col}:update`. | `update/operation.js:19-30` |
| v3-doc-041 | Sanitise and normalise dates as POST; the identifier in the path then **overwrites** any `identifier` in the body (no error when they differ). | `update/operation.js:32-47` |
| v3-doc-042 | Lookup by the path identifier only, using the PUT / PATCH / POST dedup filter of v3-common-051 (`identifyingFilter`: `_id` fallback only when `identifier` does not exist); no fallback dedup. Tie-break: sort `{identifier:-1, _id:-1}` as in v3-common-051. KD-61: t1scout stores JSON `null` identifier as absent, so PUT `_id` fallback matches that row. | `update/operation.js:36-39` |
| v3-doc-043 | **Upsert**: not found → insert as in v3-doc-010…012: needs `api:{col}:create`, the body must pass create validation (`date` or `created_at`, `app`), answer **201**. The `Location` header repeats the identifier: `/api/v3/{col}/{identifier}/{identifier}`. | `update/operation.js:49-54`, `create/insert.js:41` |
| v3-doc-044 | Found but soft-deleted → **410** `{"status":410}` (no upsert; POST revives, PUT does not). | `update/operation.js:62-64` |
| v3-doc-045 | `If-Unmodified-Since`: stored `srvModified` (or fallback) truncated to seconds **>** header → **412** `{"status":412}`. | `update/operation.js:66-72` |
| v3-doc-046 | Otherwise replace: demands `update`, read-only check, immutable fields, common validation, whole-document replacement as v3-doc-022/023. Response **200** `{"status":200,"lastModified":<ms>}` with `Last-Modified`, no `Location`. | `update/operation.js:74`, `update/replace.js:19-60` |

## Patch (`PATCH /{col}/{identifier}`)

| ID | Behaviour | Source |
|---|---|---|
| v3-doc-050 | Body check (400), then `api:{col}:update` (403), then sanitise. **No date normalisation**: `date` must already be epoch ms, `created_at` is stored as sent. | `patch/operation.js:21-31` |
| v3-doc-051 | Unknown identifier → **404** `{"status":404}`; soft-deleted → **410**; `If-Unmodified-Since` as v3-doc-045 → **412**. | `patch/operation.js:32-59` |
| v3-doc-052 | Validation: read-only check, immutable fields, then `date`/`utcOffset`/`app` rules only for those present. | `patch/validate.js:14-17`, `update/validate.js:66-96` |
| v3-doc-053 | The sent fields are `$set` on the stored document (others kept; no way to remove a field), with new `srvModified` and `modifiedBy`; duration fields recomputed using the stored document as fallback. | `patch/operation.js:77-88`, `modify.js:68-74`, `lib/treatmentDuration.js:40-68` |
| v3-doc-054 | Response **200** `{"status":200}` with `Last-Modified`. | `patch/operation.js:93-94` |

## Delete (`DELETE /{col}/{identifier}`)

| ID | Behaviour | Source |
|---|---|---|
| v3-doc-060 | Permission `api:{col}:delete`, then lookup: unknown → **404** `{"status":404}`; read-only → **422**. A soft-deleted document is found too. | `delete/operation.js:16-52` |
| v3-doc-061 | Default **soft delete**: `isValid: false`, new `srvModified`, `modifiedBy` set on **every stored form** of the document (the v3 document and any identifier-less v1 record with that `_id` in either form). Response **200** `{"status":200}`. Deleting an already soft-deleted document again answers 200 and moves its `srvModified`. | `delete/operation.js:76-100`, `modify.js:103-108`, `utils.js:138-160` |
| v3-doc-062 | `?permanent=true` (exactly this lowercase value) removes every stored form physically → **200** `{"status":200}`; nothing removed → **404**. Any other value means soft delete. | `delete/operation.js:21-25,55-73`, `modify.js:117-122` |
| v3-doc-063 | DELETE ignores `If-Unmodified-Since`. | `delete/operation.js:12-26` |

t1scout notes on DELETE (ADR 0006 §8):

- **KD-38** each stored form gets its own `srvModified`; Nightscout writes one `next()` onto every form.
- Soft delete keeps the first `deleted_at` and moves `modified_at` (`srvModified`).
- `findOne` can find a row by `_id` whose own `identifier` differs; `updateEveryForm` / `deleteEveryForm` then match nothing → **404**.

## Immutable fields

Checked on PUT, PATCH and dedup POST against the stored document (`update/validate.js:28-96`).

| ID | Behaviour | Source |
|---|---|---|
| v3-doc-070 | A stored document with `isReadOnly`, `readOnly` or `readonly` = `true` → **422** `Trying to modify read-only document` (also DELETE, v3-doc-060). | `update/validate.js:74-77` |
| v3-doc-071 | Immutable: `identifier` (not on dedup POST), `date`, `utcOffset`, `eventType`, `device`, `app`, `srvCreated`, `subject`, `srvModified`, `modifiedBy`, `isValid`. Sending one with a value different from the stored one → **400** `Field <name> cannot be modified by the client`, first in this list order. Not sending it is fine. Skipped entirely when the stored document is soft-deleted. | `update/validate.js:71-93` |
| v3-doc-072 | Exceptions when the **stored** document lacks the field: `app` and `device` accept any value; `isValid` accepts `true`; `date` accepts the same instant as the stored `created_at` (devicestatus, food, profile, treatments; never for entries, whose fallback is `date`, nor settings, which have none). Any other immutable field the stored document lacks is a modification. | `update/validate.js:28-55` |
| v3-doc-073 | Because PUT and dedup POST add `utcOffset` and `date` during normalisation, a replacement of a stored record that has no `utcOffset` fails with `Field utcOffset cannot be modified by the client`. | `generic/collection.js:185-189`, `update/validate.js:33-54` |

## Examples (generated data)

Create, then repeat the same request:

```http
POST /api/v3/entries HTTP/1.1
Authorization: Bearer <jwt>
Content-Type: application/json

{"type":"sgv","sgv":123,"direction":"Flat","device":"synthetic-cgm","date":1768464000000,"utcOffset":0,"app":"synthetic-uploader"}
```

```http
HTTP/1.1 201 Created
Last-Modified: Thu, 15 Jan 2026 08:00:01 GMT
Location: /api/v3/entries/6b840500-97d0-5933-b68e-2d5eb0d244c3

{"status":201,"identifier":"6b840500-97d0-5933-b68e-2d5eb0d244c3","lastModified":1768464001000}
```

```http
HTTP/1.1 200 OK
Last-Modified: Thu, 15 Jan 2026 08:00:02 GMT
Location: /api/v3/entries/6b840500-97d0-5933-b68e-2d5eb0d244c3

{"status":200,"lastModified":1768464002000,"identifier":"6b840500-97d0-5933-b68e-2d5eb0d244c3","isDeduplication":true}
```

Changing an immutable field with PATCH:

```http
PATCH /api/v3/entries/6b840500-97d0-5933-b68e-2d5eb0d244c3
Content-Type: application/json

{"device":"other-synthetic-cgm"}
```

```json
{"status":400,"message":"Field device cannot be modified by the client"}
```

Settings upsert (as AAPS client control does, A32 in the survey) on a missing identifier:

```http
PUT /api/v3/settings/synthetic-settings
Content-Type: application/json

{"date":1768464000000,"app":"synthetic-app","key":"value"}
```

```http
HTTP/1.1 201 Created
Location: /api/v3/settings/synthetic-settings/synthetic-settings

{"status":201,"identifier":"synthetic-settings","lastModified":1768464003000}
```

## Unknowns

- U-doc-1: MongoDB behaviour assumed, not in Nightscout code: an insert with an `_id` already in use fails
  (v3-doc-013), and a replacement whose body carries an `_id` different from the stored one (Juggluco sends `_id`
  with every document; dedup onto a v1 record with another `_id`) fails with an immutable-`_id` error → 500
  `Database error`. Confirm both by case. t1scout does not reproduce the replace half (KD-60).
- U-doc-2: How `created_at` values written by v1 (treatments, devicestatus, food, profile) are spelled, which
  decides whether fallback dedup (v3-doc-005) ever matches them. Compare against v1 storage in the pinned
  container.
- U-doc-3: PATCH bodies with dotted keys (`"a.b": 1`) or `$`-prefixed keys are passed to MongoDB `$set` as given;
  result not traced.
- U-doc-4: PUT/PATCH with `If-Unmodified-Since` on a stored document that has neither `srvModified` nor a
  fallback date (possible only in `settings` written outside v3): `floorSeconds(undefined)` throws → expected 500.
- Compat backlog (runs when v3 GET/PUT/DELETE settings routes exist, #149 / #150): both identifier filters.
  GET/DELETE find a row by `_id` when the stored identifier is `""` or another value; PUT does not. Tie-break
  `{identifier:-1, _id:-1}`.
