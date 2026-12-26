# API v3 specification

Nightscout API v3 as t1scout must reproduce it, in full. Same reference, citation style and case-ID rules as v1
(see [the API README](../README.md)): Nightscout **v15.0.9**, commit
`c6a0d8ed65637bc90d3090e6e7a0f752041c57fd`. In these files a citation path without a `lib/` prefix is relative to
`lib/api3/`.

Behaviour comes from the source (`lib/api3/**` and the server modules it calls). The bundled
`lib/api3/swagger.yaml` and `lib/api3/doc/*.md` are not used as sources.

| File | Covers |
|---|---|
| [conventions.md](conventions.md) | Mounting, collections, environment switches, request bodies, output formats, envelope, every status code and error message, v3 authentication errors and the permission per operation, the document model (`identifier`, `srvModified`/`srvCreated`, `subject`, `isValid`), date normalisation and validation, auto-prune |
| [search.md](search.md) | `GET /{col}`: filter operators and value coercion, `filter_parameters`, sort, `limit`, `skip`, `fields` |
| [documents.md](documents.md) | `POST /{col}` with dedup rules, `GET`/`PUT`/`PATCH`/`DELETE /{col}/{identifier}`, immutable fields |
| [history.md](history.md) | `GET /{col}/history[/{ms}]` with `ETag` paging, `GET /lastModified` |
| [status.md](status.md) | `GET /version`, `GET /status` with `apiPermissions` |

Case IDs: `v3-<area>-<NNN>` with areas `common`, `search`, `doc`, `history`, `status` (**122** planned
cases). Open questions: `U-<area>-<n>` at the end of each file (**14**). Rules as in v1: IDs are stable, never
renumbered; unknowns are settled by a case against the pinned container, never guessed.

Not covered: the socket.io namespaces `/storage` and `/alarm` (`lib/api3/storageSocket.js`,
`lib/api3/alarmSocket.js`), which belong to the realtime spec; JWT issuing, roles and API secret handling,
which are in [auth.md](../auth.md) (issue #16).

## Behaviours most likely to surprise an implementer

- REST v3 accepts **only a JWT** in `Authorization: Bearer`: a raw access token or the API secret answers 401
  `Bad access token or JWT`; `?token=` is ignored ([v3-common-040…042](conventions.md#authentication-and-permissions)).
- `POST` is an upsert: an existing document (by `identifier`, by `_id`, or by per-collection fallback fields) is
  **replaced whole**, needs the `update` permission, and answers 200 with `isDeduplication`
  ([v3-doc-004, 020…024](documents.md#deduplication-post-onto-an-existing-document)).
- `PUT` on a missing identifier inserts (201), on a soft-deleted one answers 410; its `Location` header repeats
  the identifier ([v3-doc-043, 044](documents.md#update-put-colidentifier)).
- `created_at` is rewritten to UTC ISO with milliseconds on every POST/PUT, in every collection, entries included
  ([v3-common-060](conventions.md#date-normalisation-and-validation)).
- Search has no default time window and no default time order: without `sort` it orders by `identifier`
  ([v3-search-003, 031](search.md)).
- Filter values that look numeric become numbers, except in `in`/`nin` lists, which are always strings
  ([v3-search-020, 025](search.md#value-coercion)).
- `history/0` and any cursor before 2000 is a 400; an empty history page has no `ETag`
  ([v3-history-002, 008](history.md)).
- `settings`: search, history (and realtime) need `api:settings:admin`, reading one document needs only
  `api:settings:read`; settings strings are not HTML-sanitised.
- `/status` computes `apiPermissions` against `api:undefined:*`, so only wildcard roles show letters
  ([v3-status-012](status.md#get-status)).
- Many error bodies have no `message` (`{"status":404}`, `{"status":410}`, `{"status":412}`), while others must be
  reproduced word for word ([v3-common-030…032](conventions.md#status-codes-and-error-bodies)).

## Client needs and resolved survey unknowns

The client survey (branch `docs/11-android-client-survey`, files docs/api/clients/aaps.md and
docs/api/clients/juggluco.md) lists what AAPS and Juggluco send. Coverage:

| Client need | Cases |
|---|---|
| AAPS status and permission letters (A1) | v3-status-001, 010…012 |
| AAPS lastModified per collection, key `food` (A2) | v3-history-020…022 |
| AAPS first load: `sort`, `sort$desc`, `limit`, `date$gt` (ms), `created_at$gt` (ISO) (A3, A5, A9, A14) | v3-search-010…031, 040 |
| AAPS history paging with `ETag` on entries, treatments, devicestatus, profile, settings (A4, A6, A7, A10, A13) | v3-history-002, 005…012 |
| AAPS settings read, 404 = no document yet (A11) | v3-doc-030…031 |
| AAPS create with `identifier`, `isDeduplication`, `deduplicatedIdentifier`, `lastModified` (A20, A23, A26, A27, A29, A30) | v3-doc-010…012, 020…024 |
| AAPS PATCH without `date`/`utcOffset`, 404 handled (A21, A24, A31) | v3-doc-050…054 |
| AAPS DELETE, `permanent=true` for settings (A22, A25, A33) | v3-doc-060…062 |
| AAPS PUT settings upsert (A32) | v3-doc-040…046 |
| AAPS word-for-word messages `Bad or missing utcOffset field`, `… cannot be modified by the client` | v3-common-032, v3-doc-071…073 |
| AAPS 401 on missing/empty Bearer | v3-common-041 |
| Juggluco v3 POST of entries and treatments with `identifier` and `_id` (J4, J5) | v3-doc-003, 011, 013, 022 |
| Juggluco v3 DELETE of treatments, expects exactly 200 (J6) | v3-doc-060…061 |

Survey unknowns answered by the source (each still gets a confirming case):

- **U-aaps-2 (ETag on history):** resolved. History is one generic operation for every collection; a non-empty
  page always carries `ETag: W/"<largest srvModified>"` and `Last-Modified` (`generic/history/operation.js:45-50`).
  An empty page carries neither (`:40-43`), which only happens when there is nothing more to read. Exception:
  a `fields` parameter without `srvModified` gives `W/"NaN"` (v3-history-009); AAPS sends no `fields`.
- **U-aaps-4 (PUT settings on a missing document):** resolved. PUT inserts when no document matches
  (`generic/update/operation.js:49-54`): 201, `identifier` = the path identifier, needs `api:settings:create`,
  and the body must pass create validation (`date` or `created_at`, non-blank `app`). Two traps: a soft-deleted
  document answers **410**, not an upsert (`:62-64`), so a settings document that was soft-deleted cannot be
  re-created by PUT (only a `permanent=true` delete, which AAPS also uses, frees the identifier); and `Location` repeats the identifier (`generic/create/insert.js:41`).
- **U-juggluco-1 (client `_id` next to `identifier`):** resolved. v3 neither rejects nor ignores it: the document
  is stored with the `_id` exactly as sent, a 24-hex string staying a string (`generic/create/insert.js:35`,
  `storage/mongoCollection/modify.js:12-22`); it is addressed by `identifier` and `_id` is never returned
  (v3-doc-011). Juggluco's v3 mode therefore works against Nightscout. Edge cases that would answer 500
  (an `_id` already used by another document, a dedup replacement onto a record with a different `_id`) depend on
  MongoDB and are listed as U-doc-1.
- Also answered in passing: U-juggluco-2 (re-POST of an existing `identifier` deduplicates: 200 with
  `isDeduplication: true`, needs `update`; a soft-deleted document is revived; v3-doc-020…022). U-aaps-3: the
  pinned source has no food-specific code in v3; food PATCH/DELETE run the generic operations
  (`generic/setup.js:62-71`). U-aaps-5, v3 part: a JWT whose subject was deleted answers **401**, not 403
  (v3-common-042).

## Decisions for the maintainer

1. `/status` `apiPermissions` defect (v3-status-012): copy it (byte-for-byte compatibility) or report true
   per-collection letters (AAPS would then skip its v2 fallback for collection-specific roles).
2. `/version` and `/status` report `storage: {"storage":"mongodb","version":…}`. t1scout stores in SQLite:
   report `sqlite` and its version, or imitate MongoDB? The survey shows AAPS reads `storage` but not what it does
   with it.
3. Upstream oddities that look like bugs: `PUT` `Location` repeating the identifier (v3-doc-043), `W/"NaN"` ETag
   with `fields` (v3-history-009), `history` not addressable as an identifier (v3-common-003). Default proposal:
   reproduce them unless a client is known to break on them, and record each choice in the compatibility cases.
4. `API3_AUTOPRUNE_*` (v3-common-070) deletes health data in the background. Support it, or leave it out?
5. Settings are not HTML-sanitised upstream (v3-common-013). Keep, or sanitise like the other collections?
