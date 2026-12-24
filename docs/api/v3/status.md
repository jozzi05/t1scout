# API v3: version and status

`GET /api/v3/version` and `GET /api/v3/status`. Shared rules are in [conventions.md](conventions.md).

Citations: `path:line` at Nightscout **v15.0.9** (`c6a0d8e`); paths without `lib/` are relative to `lib/api3/`.

## GET `/version`

| ID | Behaviour | Source |
|---|---|---|
| v3-status-001 | No authentication. Answer **200**, always JSON: `{"status":200,"result":{"version":"<server version>","apiVersion":"3.0.5","srvDate":<now ms>,"storage":{"storage":"mongodb","version":"<MongoDB version>"}}}`. `version` is the Nightscout package version (`15.0.9`). | `specific/version.js:11-24`, `shared/storageTools.js:30-57`, `storage/mongoCollection/index.js:55-63`, `index.js:63-64`, `const.json:2` |
| v3-status-002 | The storage version is read once and then cached for the process lifetime. Failure to read it → **500** `Database error`. | `shared/storageTools.js:3-27,44-45`, `specific/version.js:18-22` |

## GET `/status`

| ID | Behaviour | Source |
|---|---|---|
| v3-status-010 | Needs a valid token (401 otherwise, v3-common-041/042) but no permission. Answer **200**, always JSON: the `/version` result plus `apiPermissions`. | `specific/status.js:37-59` |
| v3-status-011 | `apiPermissions` maps collection names to a string of letters in the order `c`, `r`, `u`, `d`; collections with no letter are omitted. | `specific/status.js:14-48` |
| v3-status-012 | **Upstream defect, observable:** the loop passes each collection *name* where a collection object is expected, so `col.colName` is `undefined` and every check is for `api:undefined:create`, `api:undefined:read`, … . Letters therefore appear only for permissions that match any collection by wildcard (`*`, `api:*:*`, `*:*:read`, …), and every listed collection gets the same string. Examples: admin → `"crud"` for all six; a role with `*:*:read` → `"r"` for all six; a role with only `api:entries:read` → `{}`. | `specific/status.js:14-17,43-44` |

AAPS reads `apiPermissions` to decide whether it may upload and, when the letters are missing, falls back to
`/api/v2/authorization/debug/check/<permission>` (client survey: docs/api/clients/aaps.md, "Permissions AAPS
expects"). The defect is why that fallback is needed for collection-specific roles. Whether t1scout copies the
defect or reports the true per-collection letters is a decision for the maintainer (see
[README](README.md#decisions-for-the-maintainer)).

## Example (generated data)

```http
GET /api/v3/status HTTP/1.1
Authorization: Bearer <jwt for a subject with the admin role>
```

```json
{"status":200,"result":{"version":"15.0.9","apiVersion":"3.0.5","srvDate":1768464000000,
  "storage":{"storage":"mongodb","version":"8.0.4"},
  "apiPermissions":{"devicestatus":"crud","entries":"crud","food":"crud","profile":"crud","settings":"crud","treatments":"crud"}}}
```

## Unknowns

- U-status-1: Library matching is the cited npm `shiro-trie@0.4.10` tarball (auth-perm-001…003). Remaining
  unknown: record a container case that v3-status-012 still holds (`*:*:read` yields `r` on every listed
  collection; a collection-specific grant yields `{}`).
- U-status-2: Collection order of `apiPermissions` follows the order collections were registered
  (`generic/setup.js:38-98`: devicestatus, entries, food, profile, settings, treatments); confirm by case.
