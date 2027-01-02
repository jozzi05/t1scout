# Authentication and authorization

How Nightscout decides who a caller is and what they may do, across API v1, v2, v3 and socket.io, and how
t1scout keeps each behaviour working under [ADR 0003](../adr/0003-auth-and-audit.md). Endpoint behaviour lives in
the resource specs (API v1: `docs/api/v1/*.md`, issue #14; API v3: issue #15); each endpoint there names only the
permission string it checks. This file says how that check is answered.

All citations are `path:line` in `nightscout/cgm-remote-monitor` at **v15.0.9**
(`c6a0d8ed65637bc90d3090e6e7a0f752041c57fd`), the same pin as the v1 spec. Abbreviations used below:

| Short | File |
|---|---|
| `auth` | `lib/authorization/index.js` |
| `auth/storage` | `lib/authorization/storage.js` |
| `auth/endpoints` | `lib/authorization/endpoints.js` |
| `auth/delay` | `lib/authorization/delaylist.js` |
| `enclave` | `lib/server/enclave.js` |
| `api3/security` | `lib/api3/security.js` |
| `ws` | `lib/server/websocket.js` |
| `alarmSocket` | `lib/api3/alarmSocket.js` |
| `storageSocket` | `lib/api3/storageSocket.js` |

Permission matching is done by npm `shiro-trie@0.4.10`, the package Nightscout 15.0.9 installs
(`package-lock.json:9695-9697`). Citations `shiro-trie:<line>` mean `index.js` in that tarball
(integrity `sha512-W9uKR/lYlyBko88K5lcm8/zpmDLjS7HZsWB+cyhLLsqg+Wdr3sQIwVvDGtmZ/F63rkRjaQkHGTBDYGWQR50UQw==`).

Behaviour IDs are `auth-<area>-<NNN>`, stable and never renumbered, like the v1 IDs. Open questions are
`U-auth-<n>` under [Unknowns](#unknowns); each must be settled by a case against the pinned container.

Examples use generated values only: `0123456789abcdef…` hashes, a subject named `phone`.

## Overview

A request can carry up to two credentials: an **API secret** (as a hash) and a **token** (an access token or a
JWT). `auth.resolve` turns them into a list of permission tries ("shiros"); each endpoint then checks one
permission string against that list.

| Credential | What it is | Grants |
|---|---|---|
| API secret | SHA-1 (or SHA-512) hex of `API_SECRET` | Everything (`*`) |
| Access token | `<name>-<16 hex>`, derived from a subject's `_id` and `API_SECRET` | The subject's roles **plus** the default roles |
| JWT | HS256 token holding `{accessToken}`, 8 h lifetime, from `/api/v2/authorization/request/<token>` | Same as its access token |
| Nothing | | The default roles (`AUTH_DEFAULT_ROLES`, default `readable`) |

Where each surface accepts them:

| Surface | API secret | Access token | JWT | No credential | Failure answer |
|---|---|---|---|---|---|
| API v1 (and v1 routes under `/api/v2`) | `api-secret` header, `?secret=`, body `secret` | `?token=`, body `token`, `api-secret` header, `?secret=` | `Authorization: Bearer`, `?token=` | default roles | **401**, also for "authenticated but not permitted" |
| `/api/v2/authorization/*` | as v1 | as v1 | as v1 | default roles | 401 |
| API v3 | no | no | `Authorization: Bearer` only | **401** | 401 bad/missing credential, **403** missing permission |
| socket.io `/` (legacy) | `authorize` `{secret}` | `authorize` `{secret}` | `authorize` `{token}` | default roles | disconnect |
| socket.io `/storage` | no | `subscribe` `{accessToken}` | no | refused | ack `{success:false}` |
| socket.io `/alarm` | `subscribe` `{secret}` | `subscribe` `{accessToken}` | `subscribe` `{jwtToken}` | default roles | ack `{success:false}` |

## API secret

| ID | Behaviour | Source |
|---|---|---|
| auth-secret-001 | `API_SECRET` comes from the environment, else from the file named by `API_SECRET_FILE`. | `lib/server/env.js:117` |
| auth-secret-002 | Minimum length is **12** characters (`MIN_PASSPHRASE_LENGTH`). A shorter secret is not set at all: a boot error is recorded and the server runs as if no secret were configured. | `lib/server/env.js:121-128`, `lib/constants.json:2`, `enclave:38-39` |
| auth-secret-003 | Without a valid secret, the REST write routes are not registered (`app.enabled('api')` is false) and a boot error `API_SECRET setting is missing, cannot enable REST API` is recorded. Reads still work under the default roles. | `lib/api/index.js:17-24`, `lib/server/bootevent.js:177-180` |
| auth-secret-004 | Weak-secret notices (persistent admin notifications): entropy below 60 bits, and the secret equal to the MongoDB password. Neither blocks startup. | `lib/server/env.js:129-142` |
| auth-secret-005 | The server keeps only SHA-1 and SHA-512 hex digests of the secret (`enclave` stores the plain value too, but nothing compares against it). | `enclave:38-44` |
| auth-secret-006 | A presented secret matches if its **lower-cased** value equals the SHA-1 hex digest, or its exact value equals the (lower-case) SHA-512 hex digest. The **plain-text secret is not accepted**. Comparison is plain `==`, not constant-time. | `enclave:50-52` |
| auth-secret-007 | Where the secret is read from, in order: query `secret`, else header `api-secret`, else body `secret` (first array element's `secret` when the body is an array). The body is read only when the query `secret` and the `api-secret` header are both absent or falsy, and only a truthy body `secret`; that one is deleted from the body before the handler sees it. A body `secret` next to a query or header secret, and the `secret` of every later array element, stay in the body and are stored (t1scout: KD-97). The query and header are left in place. | `auth:72-92` |
| auth-secret-008 | The literal string `null` as a secret is treated as no secret ("TODO find what's sending this anomaly"). | `auth:145-149` |
| auth-secret-009 | A matching secret grants `*` (every permission), with no default roles needed. It is checked before any token. | `auth:176-185` |
| auth-secret-010 | The value in the secret slot is also tried as an **access token** when it is not the API secret and no JWT resolved: `api-secret: <access token>` and `?secret=<access token>` work, and so does the SHA-1 of an access token (see auth-token-005). | `auth:199-205`, `auth/storage:400-405` |

## Access tokens and subjects

Subjects and roles live in MongoDB collections `auth_subjects` and `auth_roles` (prefix from
`MONGO_AUTHENTICATION_COLLECTIONS_PREFIX`, default `auth_`) and are cached in memory; every write reloads the cache.

| ID | Behaviour | Source |
|---|---|---|
| auth-token-001 | Collections: `<prefix>subjects`, `<prefix>roles`, prefix default `auth_`. | `lib/server/env.js:156`, `auth/storage:19-20` |
| auth-token-002 | A subject is stored as `{_id, name, roles[], notes, created_at}`; only those fields are kept from a create/save body. The access token is **not stored**: it is derived on every load. | `auth/storage:43-58,121-149,192-219` |
| auth-token-003 | Derivation (only when an API secret is set): `digest = sha1(sha1hex(API_SECRET) + _id hex)`; `accessToken = <name lower-cased, non-word characters removed, first 10 chars> + "-" + first 16 hex of digest`; `accessTokenDigest = sha1(accessToken)`. Example shape: `phone-0123456789abcdef`. | `auth/storage:286-291`, `enclave:71-76` |
| auth-token-004 | Consequences of derivation: **changing `API_SECRET` changes every access token**; renaming a subject changes the visible prefix but not which tokens match (see auth-token-005); tokens cannot be revoked individually except by deleting the subject. | `auth/storage:286-291,378-387` |
| auth-token-005 | Matching (`findSubject`): take the part after the **last** `-`; if it is shorter than 16 characters, no match. Otherwise a subject matches if the whole presented value is a **prefix of `accessTokenDigest`** (so the SHA-1 hex of the token, or any ≥16-character prefix of it, works), or the last part is a **prefix of `digest`** (so the name part is ignored and 16–40 hex of the digest work). No constant-time comparison. | `auth/storage:368-398` |
| auth-token-006 | An array of tokens (e.g. `?token[]=a&token[]=b`) is tried element by element; the first match wins. | `auth/storage:390-397` |
| auth-token-007 | A matched subject's permissions are its roles' tries **plus the default-role tries** (`AUTH_DEFAULT_ROLES`). So on the shipped `readable` default every valid token can read everything. | `auth:249-265` |
| auth-token-008 | Deleting a subject reloads the cache at once; its token and any JWT naming it stop resolving on the next request. | `auth/storage:178-190`, `auth:207-215` |
| auth-token-009 | Subjects or roles stored without a string `name` are skipped on load; writes without a non-blank `name` answer **400** `{"status":400,"message":"Bad Request","description":"A name is required"}`. | `auth/storage:64-78,129-132,204-207`, `auth/endpoints:15-21` |

## JWT and `/api/v2/authorization/request/{token}`

| ID | Behaviour | Source |
|---|---|---|
| auth-jwt-001 | `GET /api/v2/authorization/request/{accessToken}` needs no other credential. On a match it answers **200** `{"token": <jwt>, "sub": <subject name>, "permissionGroups": [[...role permissions]...], "iat": <s>, "exp": <s>}`. `permissionGroups` lists the permissions of the subject's roles followed by the default roles (deduplicated by role name). | `auth/endpoints:31-39`, `auth:306-334` |
| auth-jwt-002 | No match (unknown or deleted token, or a value whose last `-` part is under 16 characters) → **401** `{"status":401,"message":"Unauthorized","description":"Invalid/Missing"}`. | `auth/endpoints:34-38`, `auth/storage:381-383` |
| auth-jwt-003 | The path parameter may itself be a valid JWT: its `accessToken` is used, so a JWT can be exchanged for a fresh one indefinitely while the subject exists. | `auth:309-314` |
| auth-jwt-004 | This endpoint is **not throttled** and does not raise the failed-authentication admin notice: it calls `authorize` directly, not `resolve`. | `auth/endpoints:31-32`, `auth:306-334` |
| auth-jwt-005 | JWT: `jsonwebtoken` (`package-lock.json`: 9.0.3) default algorithm HS256, payload `{accessToken, iat, exp}`, `expiresIn` **8 h**. No `sub`, `iss` or `aud` claim. | `enclave:58-61`, `auth:320` |
| auth-jwt-006 | Signing key: the file `node_modules/.cache/_ns_cache/randomString`, 1024 random bytes as hex, written by `npm run post-generate-keys` during `npm install`/`npm ci`. Nothing in `lib/` calls `setJWTKey`. In the Docker build the file is created in the builder stage and copied into the image, so every container started from one image shares the key. | `enclave:21-30,54-56`, `package.json:47,51`, `bin/generateRandomString.js:1-4`, `Dockerfile:20,38` |
| auth-jwt-007 | Verification: `jwt.verify` with that key; any failure (bad signature, expired, malformed) yields "no token". A verified JWT is then resolved through its `accessToken` exactly like auth-token-005, so a JWT for a deleted subject fails like a wrong credential. | `enclave:63-69`, `auth:189-215` |

## Roles and permissions

| ID | Behaviour | Source |
|---|---|---|
| auth-role-001 | Built-in roles, added when no stored role has the same name: `admin` `["*"]`, `denied` `[]`, `status-only` `["api:status:read"]`, `readable` `["*:*:read"]`, `careportal` `["api:treatments:create"]`, `devicestatus-upload` `["api:devicestatus:create"]`, `activity` `["api:activity:create"]`. A stored role with a built-in name replaces it. | `auth/storage:231-239,264-271` |
| auth-role-002 | A role is `{_id, name, permissions[], notes, created_at}`. Unknown role names on a subject or in the defaults are ignored. | `auth/storage:53,328-355` |
| auth-role-003 | `AUTH_DEFAULT_ROLES` (setting `authDefaultRoles`, default `readable`) is a **list** split on comma, space or colon. | `lib/settings.js:39`, `lib/authorization/defaultroles.js:12-14`, `auth:19` |
| auth-role-004 | Deprecated `TREATMENTS_AUTH=off` appends ` careportal` to the default roles. | `lib/server/env.js:206-209` |
| auth-role-005 | Boot notices: default roles containing `readable` → "Nightscout readable by world"; `readable` + `careportal` → "…open to treatment entry". | `lib/server/bootevent.js:21-35,182-185` |
| auth-perm-001 | Permission strings are Shiro-style `domain:resource:action`, matched by `shiro-trie`. A granted string covers everything below it (`api:entries` grants `api:entries:read`); `*` in a granted string matches any one part. | `shiro-trie:21-22,45-48,60-71,216-226` |
| auth-perm-002 | A checked string containing commas (`api:treatments:create,update,delete`) requires **every** expansion. | `shiro-trie:142-159,242-246` |
| auth-perm-003 | A checked string containing `*` (`*:*:read`, `api:*:read`) only matches grants that have `*` in that position. `api:entries:read` alone does **not** satisfy `*:*:read` or `api:*:read`. | `shiro-trie:63-71` |
| auth-perm-004 | A credential that fails to resolve gets **no** permissions at all, not the defaults: a wrong secret on a world-readable site is refused (401) where no secret would be served. | `auth:217-227,286-294` |
| auth-perm-005 | A checked string containing commas requires every expansion **within one role's trie**. Across roles, `checkMultiple` ORs whole `check()` results; each role is one trie. | `shiro-trie:242-246`, `auth:123-129`, `auth/storage:328-336` |

### Permission strings checked

v1 routes check one string each (see the v1 resource specs); writes also pass the read check (v1-query auth note).
The full set checked by v15.0.9:

| Permission | Where | Source |
|---|---|---|
| `api:entries:read` `:create` `:delete` | v1 entries, `/api/v2/properties`, `/api/v2/ddata` | `lib/api/entries/index.js:58,849,864,876,896`, `lib/api2/properties.js:44`, `lib/data/endpoints.js:67` |
| `api:treatments:read` `:create` `:update` `:delete` | v1 treatments, `/api/v2/properties`, `/api/v2/ddata` | `lib/api/treatments/index.js:26,146,174,191,194`, `lib/api2/properties.js:45`, `lib/data/endpoints.js:68` |
| `api:devicestatus:read` `:create` `:delete` | v1 devicestatus | `lib/api/devicestatus/index.js:48,180,224,245` |
| `api:profile:read` `:create` `:update` `:delete` | v1 profile | `lib/api/profile/index.js:22,93,126,150,169` |
| `api:food:read` `:create` `:update` `:delete` | v1 food | `lib/api/food/index.js:22,46,78,109` |
| `api:activity:read` `:create` `:update` `:delete` | v1 activity | `lib/api/activity/index.js:25,106,108,120` |
| `api:status:read` | v1 status | `lib/api/status.js:14` |
| `api:<storage>:read` | v1 `/count`, `/slice` on treatments/devicestatus | `lib/api/entries/index.js:786-796` |
| `api:*:read` | `/api/v2/summary`, Alexa, Google Home, socket.io read | `lib/api2/summary/index.js:113`, `lib/api/alexa/index.js:19`, `lib/api/googlehome/index.js:18`, `ws:142`, `alarmSocket:41-51` |
| `api:pebble,entries:read` | `/pebble` | `lib/server/pebble.js:217` |
| `notifications:*:ack` | v1 notifications ack, `/alarm` socket ack | `lib/api/notifications-api.js:24`, `alarmSocket:164,234` |
| `notifications:loop:push` | `/api/v2/notifications/loop` | `lib/api2/notifications-v2.js:21` |
| `authorization:debug:test` | v1 `/experiments` | `lib/api/experiments/index.js:11` |
| `admin:api:subjects:read` `:create` `:update` `:delete` | `/api/v2/authorization/subjects` | `auth/endpoints:48,58,68,78` |
| `admin:api:roles:list` `:create` `:update` `:delete` | `/api/v2/authorization/roles` | `auth/endpoints:88,92,102,112` |
| `admin:api:permissions:read` | `/api/v2/authorization/permissions[/trie]` | `auth/endpoints:41,45` |
| `api:<collection>:read` `:create` `:update` `:delete` | API v3 per collection (issue #15) | `lib/api3/generic/*/operation.js`, e.g. `lib/api3/generic/read/operation.js:18` |
| `api:settings:admin` | API v3 search/history on `settings`, `/storage` socket for `settings` | `lib/api3/generic/search/operation.js:19-20`, `lib/api3/generic/history/operation.js:127-128`, `storageSocket:98` |
| `*:*:read` `*:*:write` `*:*:admin` | `verifyauth`, `adminnotifies` (reported, never enforced) | `lib/api/verifyauth.js:12-17`, `lib/api/adminnotifiesapi.js:12` |
| `api:*:create,update,delete`, `api:treatments:create,update,delete` | legacy socket writes | `ws:143-144` |

No route checks a `:write` action, so `*:*:write` (verifyauth `canWrite`) is only true for `*` or a role that
literally grants `*:*:write`.

## API v1 (and v1 under `/api/v2`)

The v1 app is also mounted under `/api/v2` (`lib/api2/index.js:12`), so everything here applies to
`/api/v2/entries` etc. too.

| ID | Behaviour | Source |
|---|---|---|
| auth-v1-001 | Every route runs `isPermitted(<permission>)`: credentials are read (auth-secret-007, auth-v1-002), resolved, and checked. | `auth:275-299` |
| auth-v1-002 | Token sources, in order: `Authorization` header split on one space into exactly `Bearer` (case-sensitive) and a value; else query `token`; else body `token` (first array element's when the body is an array). The body is read only when there is no Bearer value and no truthy query `token`, and only a truthy body `token`; that one is deleted from the body, even when it doesn't resolve. Otherwise, and for every later array element, it stays in the body and is stored (t1scout: KD-97). A query/body token is passed through `authorize`, so it may be an access token or a JWT. | `auth:26-63` |
| auth-v1-003 | `Authorization: Bearer <value>` must carry a **JWT**: a raw access token there does not resolve. A present Bearer header stops the query/body token from being read. | `auth:32-39,189-205` |
| auth-v1-004 | An empty Bearer (`Bearer `) gives an empty token, so the query/body token is read instead; with none, the caller is anonymous (default roles). | `auth:32-39` |
| auth-v1-005 | Denied → **401** `{"status":401,"message":"Unauthorized","description":"Invalid/Missing"}` for both "bad credential" and "valid credential without the permission". v1 never answers 403 for auth. Sent with `res.status(401).json`, so `Content-Type: application/json; charset=utf-8`. | `auth:286-295` |
| auth-v1-006 | Each `isPermitted` call registers its permission in `seenPermissions`, listed by `/api/v2/authorization/permissions`. `/debug/check/{permission}` registers any caller-chosen string. | `auth:98,276`, `auth/endpoints:41-47,122-126` |

### `GET /api/v1/verifyauth`

| ID | Behaviour | Source |
|---|---|---|
| auth-v1-010 | No permission is required. Always **200** with `{"status":200,"message":{"canRead":…,"canWrite":…,"isAdmin":…,"message":"OK"\|"UNAUTHORIZED","rolefound":"FOUND"\|"NOTFOUND","permissions":"DEFAULT"\|"ROLE"}}` (`description` is undefined and so absent). | `lib/api/verifyauth.js:9-30`, `lib/middleware/send-json-status.js:4-15`, `lib/api/index.js:158` |
| auth-v1-011 | `canRead`/`canWrite`/`isAdmin` check `*:*:read`/`*:*:write`/`*:*:admin` (auth-perm-003). `message` is `OK` only when `canRead` and the caller presented a credential that resolved. | `lib/api/verifyauth.js:12-18,24` |
| auth-v1-012 | Results by caller: API secret → all true, `OK`, `NOTFOUND`, `ROLE`. Token with `readable` → `canRead` true, `OK`, `FOUND`, `ROLE`. No credential on `readable` default → `canRead` true, `UNAUTHORIZED`, `DEFAULT`. Bad credential → all false, `UNAUTHORIZED`, `NOTFOUND`, `ROLE`. | `lib/api/verifyauth.js:10-27`, `auth:166-185,225-226` |
| auth-v1-013 | Uses `resolveWithRequest`, so it is throttled like any other check (auth-throttle-001). | `auth:106-113` |

t1scout serves it behind the legacy flag `v1.verifyauth` ([legacy-flags.md](legacy-flags.md)). Public read is off by
default, so a caller without a credential gets all false with `DEFAULT`; with a public-read role the checks run on that
role. A credential from a disabled source (`api-secret.header`, `api-secret.query`) counts as a bad credential
(`ROLE`, all false). The `*:*:` checks run on the caller's permissions written as Nightscout strings
([ADR 0005](../adr/0005-roles-and-permissions.md) §5), so `*` (API secret, `legacy-admin`) gives all true and holding
every read gives `canRead`. Throttling (auth-v1-013) is whatever rate limit credential resolution gets (issue #163);
there is none yet. `/api/v1/verifyauth.json` answers the same, as in Nightscout.

### `GET /api/v1/experiments/test`

| ID | Behaviour | Source |
|---|---|---|
| auth-v1-020 | Runs `isPermitted('authorization:debug:test')`, which only `*` grants (the API secret, or a token with the `admin` role). Permitted → **200** `{"status":"ok"}`; otherwise the v1 401 (auth-v1-005), also for a valid token with `readable`, in `?token=` or as a raw token in `api-secret`. | `lib/api/experiments/index.js:9-15`, `lib/api/index.js:37-40` |

t1scout serves it behind the legacy flag `v1.experiments.test` and lets any credential that resolves pass, also a token
without roles (see [Compatibility vs. our defaults](#compatibility-vs-our-defaults)). Through the v1 suffix rewrite t1scout
also answers `/api/v1/experiments/test.json`, which Nightscout doesn't serve; no client calls it.

## API v2 authorization endpoints

Mounted at `/api/v2/authorization` (`lib/api2/index.js:14`). Bodies: JSON, URL-encoded or raw
(`auth/endpoints:23-29`). Permissions in the table above.

| ID | Behaviour | Source |
|---|---|---|
| auth-v2-001 | `GET /request/{accessToken}`: see auth-jwt-001…004. | `auth/endpoints:31-39` |
| auth-v2-002 | `GET /debug/check/{permission}` → **200** `{"check":true}` when permitted, else the v1 **401**. | `auth/endpoints:122-126` |
| auth-v2-003 | `GET /subjects` returns `[{_id, name, accessToken, roles, notes}]`: the derived **access tokens are served** to any caller with `admin:api:subjects:read`. | `auth/endpoints:48-56` |
| auth-v2-004 | `POST /subjects`, `POST /roles` insert and answer the stored document; `PUT` replaces by `_id` (upsert), keeping stored `notes`/`created_at` when absent; missing or bad `_id` on PUT → **500** `Mongo Error` with `Missing _id for update` / `Invalid _id format: …`. | `auth/endpoints:58-76,92-110`, `auth/storage:31-41,102-119,192-219` |
| auth-v2-005 | `DELETE /subjects/{_id}`, `/roles/{_id}` delete by either `_id` form and answer `{}`. | `auth/endpoints:78-86,112-120`, `auth/storage:178-190` |
| auth-v2-006 | `GET /roles` returns stored and built-in roles sorted by name. | `auth/endpoints:88-90`, `auth/storage:264-271` |

## API v3

| ID | Behaviour | Source |
|---|---|---|
| auth-v3-001 | Every v3 operation (except `/version`) first authenticates, then demands its permission. | `lib/api3/index.js:76-97`, e.g. `lib/api3/generic/read/operation.js:18,64` |
| auth-v3-002 | Only `Authorization: <scheme> <jwt>` is read, split on one space into exactly two parts, scheme compared **case-insensitively** to `bearer`. No query token, no `api-secret`, no default roles for anonymous callers. | `api3/security:21-32` |
| auth-v3-003 | Missing header, wrong scheme, extra spaces, or an **empty value (`Bearer `)** → **401** `{"status":401,"message":"Missing or bad access token or JWT"}`. | `api3/security:29-32`, `lib/api3/const.json:37`, `lib/api3/shared/operationTools.js:29-46` |
| auth-v3-004 | A value that does not resolve (bad signature, expired, a raw access token, a JWT whose subject was deleted) → **401** `{"status":401,"message":"Bad access token or JWT"}`. Goes through `resolve`, so it is throttled. | `api3/security:34-38`, `lib/api3/const.json:36`, `auth:189-227` |
| auth-v3-005 | Authenticated but lacking the permission → **403** `{"status":403,"message":"Missing permission api:<collection>:<action>"}`. | `api3/security:67-78`, `lib/api3/const.json:38` |
| auth-v3-006 | The JWT's subject gets its roles **plus default roles** (auth-token-007). | `auth:209,249-265` |
| auth-v3-007 | `POST` passes if the caller has `create` **or** `update` (it may dedupe into a replace); the chosen branch then demands the exact one. `PUT` likewise. | `lib/api3/generic/create/operation.js:25-33`, `lib/api3/generic/update/operation.js:23-30` |
| auth-v3-008 | `/api/v3/status` reports `apiPermissions` per collection as a subset of `crud` letters. | `lib/api3/specific/status.js:14-48` |
| auth-v3-009 | `API3_SECURITY_ENABLE=false` (env, also `CUSTOMCONNSTR_`-prefixed) turns authentication off: every caller gets `*`. Default on. | `api3/security:15-19`, `lib/api3/index.js:20-28,69`, `lib/api3/const.json:3` |
| auth-v3-010 | No request `Date` header is checked and no HTTPS check is applied (the message `Not using SSL/TLS` is defined but unused). | `lib/api3/const.json:39`; no reference to either in `lib/` (searched) |

## socket.io

All three namespaces share one server (`ws:94-111`). Realtime payloads are a separate spec.

| ID | Behaviour | Source |
|---|---|---|
| auth-ws-001 | `/` (legacy): a client sends `authorize` `{client, secret, token, history, status}`. `secret` is resolved as in auth-secret-006/010, `token` must be a **JWT** (a raw access token there fails). | `ws:126-147,860-890`, `auth:189-205` |
| auth-ws-002 | Result: `read` = `api:*:read`, `write` = `api:*:create,update,delete`, `write_treatment` = `api:treatments:create,update,delete`. The ack callback receives that object. With `read` the socket joins `DataReceivers` and gets a full `dataUpdate`. | `ws:141-145,872-888` |
| auth-ws-003 | A credential that fails to resolve → the socket is **disconnected** without ack. No credential → default roles. | `ws:864-870`, `auth:166-174` |
| auth-ws-004 | `loadRetro` on a socket that never sent `authorize` is answered with the default-role read decision. `dbAdd`/`dbUpdate`/`dbUpdateUnset`/`dbRemove` without `authorize` → `{"result":"Not authorized"}`; without the write flag → `{"result":"Not permitted"}`. | `ws:262-289,333-345` |
| auth-ws-005 | The web page sends `secret` = SHA-1 of the typed secret, or `token` = the JWT it got from `/api/v2/authorization/request/…` (with `secret: null`). | `lib/client/index.js:1114-1123`, `lib/client/hashauth.js:423-429` |
| auth-ws-010 | `/storage`: `subscribe` with `{accessToken, collections?}`. Only `accessToken` is read, as a raw access token (no JWT, no secret); missing or not found → ack `{"success":false,"message":"Missing or bad accessToken"}`. Not throttled. | `storageSocket:57-80`, `lib/api3/const.json:45` |
| auth-ws-011 | Joins one room per requested (or every enabled) collection the subject may read (`api:<col>:read`; `settings` needs `api:settings:admin`). None → `{"success":false,"message":"Unauthorized to receive any collection"}`, else `{"success":true,"collections":[…]}`. | `storageSocket:90-114`, `lib/api3/const.json:46` |
| auth-ws-020 | `/alarm`: on connect the socket is admitted to `AlarmReceivers` if the **default roles** grant `api:*:read`, before any `subscribe`. | `alarmSocket:80-129,41-51` |
| auth-ws-021 | `subscribe` with `accessToken` → resolved as a raw access token (not throttled); else with `secret`/`jwtToken` → `resolve` (throttled); with no credential → default roles without delay. `AUTHENTICATION_PROMPT_ON_LOAD=true` refuses credential-less subscribes. | `alarmSocket:148-272,64-69`, `lib/settings.js:74` |
| auth-ws-022 | Success ack: `{"success":true,"message":"Subscribed for alarms"}` (+ `read`, `ack` for the web path). `ack` events are honoured only with `notifications:*:ack`. | `alarmSocket:164-181,232-263` |

t1scout CONNECT clones the Engine.IO handshake request and runs the same v1 credential sources as HTTP (`api-secret`, `?secret=`, `?token=`, `Authorization: Bearer`). The CONNECT `auth` payload is ignored. A CONNECT with no credential is allowed: the stored caller is anonymous, or the public-read role when public read is on. A presented credential that does not resolve fails the CONNECT with `connect_error` and message `Unauthorized`. A storage failure fails the CONNECT with `connect_error` and message `Internal Server Error`. Nightscout ignores handshake credentials; a presented handshake credential that does not resolve is **KD-87**.

The stored CONNECT caller is used only where Nightscout uses default roles at connect (`/alarm` admission, auth-ws-020). `/storage` `subscribe` resolves its own `accessToken` (auth-ws-010) and never inherits or widens from the connect caller. Every event handler checks its permission. AAPS still authenticates in `subscribe`.

## Failed-authentication throttling and notices

| ID | Behaviour | Source |
|---|---|---|
| auth-throttle-001 | Every `resolve` call (v1, v2, v3, legacy socket, `/alarm` with a credential) first **waits** if the client address or the presented credential failed recently, even when this attempt would succeed or carries no credential. | `auth:151-164`, `auth/delay:156-190` |
| auth-throttle-002 | Each failure adds `authFailDelay` ms (setting `AUTH_FAIL_DELAY`, default 5000) to both keys, cumulatively. A success clears both keys. Entries are swept 60 s after they expire; at most 10 000 address and 10 000 credential keys, keyed by a salted SHA-256. | `auth/delay:6-29,102-122,168-196,204-210`, `lib/settings.js:70` |
| auth-throttle-003 | The address is the client IP as resolved under `TRUST_PROXY`. Unset, it is read from `X-Forwarded-For` and similar headers with no trust boundary, so a caller can vary it; the server logs a warning saying so at boot. | `auth/delay:62-100,116-117`, `lib/server/client-ip.js:17,73` |
| auth-throttle-004 | Each failure emits an admin notification "Failed authentication" naming the client IP. | `auth:217-223` |
| auth-throttle-005 | Not throttled: `/api/v2/authorization/request/…`, `/storage` subscribe, `/alarm` subscribe with `accessToken`. | `auth/endpoints:31-32`, `storageSocket:60-61`, `alarmSocket:152-153` |

## How clients authenticate

From the client surveys (branch `docs/11-android-client-survey`, files `docs/api/clients/README.md`,
`xdrip.md`, `aaps.md`, `juggluco.md`; not on staging yet). Other clients (Loop, Trio, Nightguard, …) are not
surveyed yet.

| Client | Sends | Nightscout path | Depends on |
|---|---|---|---|
| Web UI | `api-secret` SHA-1 from the typed secret; `?token=` in the page URL, exchanged for a JWT | auth-secret-006, auth-jwt-001, auth-ws-005 | SHA-1 hex accepted; JWT accepted on socket `/` |
| xDrip+ (uploader and follower) | `api-secret: <SHA-1 hex of URL user-info>` on API v1; nothing for anonymous follower | auth-secret-006, auth-secret-010, auth-token-005 | SHA-1 of the secret, **or of an access token** if a user typed one (auth-token-005 accepts it); anonymous reads when default roles allow |
| AAPS | `GET /api/v2/authorization/request/<token>` → `Authorization: Bearer <jwt>` on API v3; first request has `Bearer ` (empty); refresh on 401/403, retried once; raw access token in `/storage` and `/alarm` `subscribe`; `/debug/check/api:settings:create` | auth-jwt-001…007, auth-v3-002…005, auth-ws-010, auth-ws-021, auth-v2-002 | **401 on empty Bearer**; 401 on deleted token at `request/`; no `Date` check |
| Juggluco | v1: `api-secret` SHA-1; v3 ("test V3"): JWT from `request/<token>`, reused until `exp`; on failure sends an empty `Authorization` | auth-secret-006, auth-jwt-001, auth-v3-003 | `exp` in seconds; 401 on empty header |

### Survey unknowns this spec settles

| Unknown | Answer at v15.0.9 |
|---|---|
| U-aaps-5 (deleted token, 401 vs 403) | `request/<deleted token>` → **401** (auth-jwt-002). A still-valid JWT whose subject was deleted → **401** `Bad access token or JWT` on v3, not 403 (auth-v3-004). 403 only means "valid caller, missing permission" (auth-v3-005). AAPS's refresh then gets 401 and raises `InvalidAccessTokenException`. |
| Empty Bearer token (survey README, AAPS note) | v3: **401** `Missing or bad access token or JWT` (auth-v3-003). v1: treated as no token (auth-v1-004). |
| U-aaps-6 (`Date` header) | Not checked anywhere (auth-v3-010). |
| U-juggluco-5 (empty `Authorization` on v3) | **401** `Missing or bad access token or JWT` (auth-v3-003); whether Juggluco has another fallback is a client question and stays open there. |
| U-xdrip-1 (server side) | Nightscout accepts the SHA-1 of an access token in `api-secret` (auth-secret-010, auth-token-005), so a user who typed a token into the xDrip+ URL is served. Whether anyone does is still open. |

## Compatibility vs. our defaults

How each legacy behaviour maps onto [ADR 0003](../adr/0003-auth-and-audit.md). "Keep" means byte-compatible
behaviour for clients; "Change" means a deliberate difference, with the client impact stated. D1–D4 refer to
the [decisions](#decisions) below.

| Legacy behaviour | IDs | t1scout | Client impact |
|---|---|---|---|
| `api-secret` header / `?secret=` / body `secret` as SHA-1 (any case) or SHA-512 hex | auth-secret-006…008 | **Keep** while legacy secret is enabled. Store only keyed hashes of the digests (D2); compare in constant time. **Change:** body `token` and `secret` are dropped from every stored record (see below and KD-97), not only where Nightscout strips them. Never log query strings containing `secret`/`token`. | None. |
| Plain-text secret not accepted | auth-secret-006 | **Keep** (accepting it would widen the attack surface). | None. |
| Minimum length 12 | auth-secret-002 | **Change:** 32 for new secrets (ADR), with generator and permanent UI warning; legacy secret can be turned off. An imported 12–31 character secret is accepted as legacy and expires after 90 days (D1). | None on migration; devices must be given a new credential within 90 days (D1). |
| Secret grants `*` | auth-secret-009 | **Keep** for compatibility; the UI offers one-click replacement by per-device tokens. | None. |
| Secret slot also accepts an access token or its SHA-1 | auth-secret-010, auth-token-005 | **Keep**, matching only the exact secret part after the last `-`, or the exact lower-case SHA-1 hex of the full token (upper case fails in Nightscout too). Prefix matching (16–40 hex) is not reproduced (KD-89). | A client that sends a truncated hash would fail; none surveyed does (U-auth-2). |
| Access tokens derived from `API_SECRET` + subject `_id`; not stored; change when the secret changes; served by `GET /subjects` | auth-token-002…005, auth-v2-003 | **Change:** new tokens are random, stored as keyed hashes, individually revocable (ADR). Token format `<name>-<16+ hex>` kept so clients that parse or validate it keep working (new tokens: 32 hex, #146). Existing tokens are re-derived at import and kept as legacy (D2). `GET /subjects` serves `accessToken` only for migrated tokens and tokens created through the v2 API (D3). | None on migration; legacy tokens expire after 90 days (D1). |
| Tokens also get the default roles | auth-token-007, auth-v3-006 | **Change:** t1scout has no default roles; a credential has exactly its roles. Migration adds the source site's default roles to every migrated subject explicitly (D4). | None on migration (D4). |
| Roles and Shiro permission strings, built-in roles | auth-role-001…002, auth-perm-001…003,005 | **Keep at the edge only:** the v2 admin API and migration accept and return these strings with their matching semantics (including comma = all, `*` per part), translated to and from t1scout's explicit permission model and never stored ([ADR 0005](../adr/0005-roles-and-permissions.md)). | None. |
| Comma check whose expansions sit on two roles | auth-perm-005 | **Change:** t1scout presents the caller's union as one list, so the check passes. Nightscout ORs per-role `check()` results, so the check fails. | `GET /api/v2/authorization/debug/check/{permission}` and the `*:*:` checks of `GET /api/v1/verifyauth` (every read spread over two roles gives `canRead`) only. Endpoint authorization uses explicit permissions. |
| `AUTH_DEFAULT_ROLES=readable` (world-readable) | auth-role-003…005, auth-perm-004 | **Change:** default is `denied`; public read is opt-in (ADR). | xDrip+ followers without a secret, Nightscout web viewers and other anonymous readers get 401 until the user enables public read or gives them a token. |
| `TREATMENTS_AUTH=off` adds `careportal` | auth-role-004 | **Change:** not supported; anonymous writes are never possible. | None surveyed. |
| Bad credential → no permissions (not defaults) | auth-perm-004 | **Keep**. | None. |
| v1: 401 `Invalid/Missing` for both "bad credential" and "not permitted" | auth-v1-005 | **Keep** (clients key on 401). | None. |
| v1: `Bearer` (case-sensitive) must be a JWT; `?token=` may be token or JWT; empty Bearer = anonymous | auth-v1-002…004 | **Keep**. | None. |
| v3: Bearer JWT only; empty → 401 `Missing or bad…`; unresolved → 401 `Bad access token…`; missing permission → 403 | auth-v3-002…005 | **Keep** exactly; AAPS depends on the 401 on empty Bearer. | None. |
| JWT: HS256, `{accessToken}`, 8 h, exchange endpoint unthrottled, JWT re-exchangeable | auth-jwt-001…007 | **Keep** response shape, `exp`/`iat` in seconds and 8 h lifetime. **Change:** signing key set per installation by the operator (`T1SCOUT_JWT_KEY`), outside the database (D2; not shared per image); exchange endpoint rate-limited; JWTs carry the token's id so revoking a token invalidates its JWTs. | None, as long as a refused exchange answers 401. |
| `API3_SECURITY_ENABLE=false` | auth-v3-009 | **Change:** not supported. | None surveyed. |
| `verifyauth` reports `*:*:` checks, always 200 | auth-v1-010…013 | **Keep** shape and semantics. | None. |
| `experiments/test` needs `authorization:debug:test`, which only `*` grants | auth-v1-020 | **Change:** any credential that resolves passes, also a token without roles ([ADR 0005](../adr/0005-roles-and-permissions.md) §6). No credential or a bad one still gets the v1 401. | Loop and xDrip4iOS can check a scoped device token, not only the API secret. |
| `/debug/check/{permission}` registers arbitrary strings in `seenPermissions` | auth-v1-006, auth-v2-002 | **Keep** the answer; **Change:** do not grow a list from caller input. | None. |
| socket `/` `authorize`, `/storage` and `/alarm` `subscribe` | auth-ws-* | **Keep** message and ack shapes. **Change:** `/storage` and `/alarm` token checks go through the same rate limit as REST; `/alarm` connect-time admission follows the t1scout default (none unless public read). | Anonymous `/alarm` listeners need public read, like REST. |
| Throttling: 5 s cumulative delay per failure, before checking, keyed by IP and credential; IP spoofable without `TRUST_PROXY` | auth-throttle-001…005 | **Change:** rate limiting on every auth path (ADR) without delaying successful requests by a different credential; trusted-proxy setting required to key on IP. Exact algorithm is an implementation issue. | AAPS retries once after 401/403 and then backs off; must not be locked out by a single failed refresh. |
| Failed-auth admin notification | auth-throttle-004 | **Change:** recorded as an audit entry (ADR: every auth event); UI may summarise. | None. |
| Subject/role create/update/delete via v2 | auth-v2-004…005 | **Keep** API; each write records an audit entry (ADR: every token change). | None. |
| No audit trail for auth events | | **Change:** sign-ins, failed auth, token create/revoke, role changes, secret enable/disable/rotate are audited. Reads only if opted in. Failed-auth audit rows are aggregated: one row per client address and kind per 15-minute window, never a write on the failed request ([ADR 0003](../adr/0003-auth-and-audit.md#amendment-2027-01-02-failed-authentication-audit-entries), #486). A wrong secret next to a valid token is counted too, while the request is served under the token as before (#547). Storing the secret on first start writes one `secret_enable` row with actor `system` and no subject or target. | None. |
| People sign in with the API secret (web UI) | auth-ws-005 | **Change:** people use passkeys or GitHub (ADR); the API secret is for devices only. | Web UI is t1scout's own; no client impact. |

t1scout request authentication (issue #141) adds these differences on top of the table:

- Public read is off by default. A request that presented a credential, including one that failed, never receives the public-read role.
- Query arrays and duplicate keys (`?token=a&token=b`, `?token[]=`, `?token[0]=`, and the same forms for `secret`) are a presented credential that does not resolve. Duplicate `api-secret` headers are the same.
- More than one `Authorization` header is a presented credential that does not resolve on v1, and `Bad access token or JWT` on v3.
- A presented credential longer than 4096 bytes does not resolve and is not hashed or looked up.
- The `api-secret` header is read only while `api-secret.header` is served. Query `?secret=` is read only while `api-secret.query` is served (default off). A value from a disabled source is a failed credential. The server logs a warning for it once per source and client address per 15-minute window, and the repeats at debug ([ADR 0003](../adr/0003-auth-and-audit.md#amendment-2027-01-02-failed-authentication-audit-entries)).
- Body `secret` and body `token` are not read as credentials yet (#374). They are never stored or returned either ([ADR 0006](../adr/0006-storage-schema.md) KD-97): the one shared step that stores a record's unknown fields (and device status's original copy) drops top-level `token` and `secret` from every document of every collection, every array element, whatever the request's credential source, on v1 writes, in the stores the v3 facades use and on import. Unknown-field levels nested in a profile (stores, schedule items) lose them too; nested objects of a device status keep them. Rows stored earlier keep them in the database and are filtered on read, so they are never returned. Nightscout deletes them only in the cases in auth-secret-007 and auth-v1-002 and otherwise stores and returns them.
- `permissions_of_token` / role load `Corrupt` or `Db` answers **500**, never an empty permission set and never public read. v1/v2 body: `{"error":{"message":"Internal Server Error","status":500}}`. v3 body: `{"status":500,"message":"Internal Server Error"}`. `Content-Type` is `application/json`.
- API v3 never uses public read.

t1scout API secret (issue #142) adds these, on top of the table and the list above:

- **Bootstrap only (D2).** `API_SECRET`, else the file named by `API_SECRET_FILE`, is read on every start but used
  only when the database holds no secret yet. Then it is stored and the log says `API secret stored from
  API_SECRET` (or `API_SECRET_FILE`). Later starts use the stored secret:

  | Stored secret | Value set | Result |
  |---|---|---|
  | none | none | No secret; `info` "no API secret is set". |
  | none | 32+ characters | Stored, in one `BEGIN IMMEDIATE` transaction. |
  | none | under 32 characters | Startup error naming the variable; nothing stored. |
  | yes | none | Stored secret used; `info` "using the stored API secret". |
  | yes | same secret | Stored secret used; `API_SECRET` gives a `warn` to remove it from the environment, `API_SECRET_FILE` a `debug` line. |
  | yes | different (any length) | Stored secret used; the value is ignored with a `warn` naming the variable and pointing at [Changing or recovering the API secret](../deploy/docker.md#changing-or-recovering-the-api-secret). |

  Replacing the stored secret is host recovery (#162 `t1scout admin reset-secret`, by hand until then).
- **32 characters** for a new secret, counted in Unicode scalar values (JS counts UTF-16 units; they differ only
  for characters outside the BMP). Nightscout accepts 12 (auth-secret-002) and has no entropy or MongoDB-password
  notices here (auth-secret-004). Shorter legacy secrets arrive only through import (#208, D1).
- **Both variables set** (non-empty) is a startup error. Nightscout uses `API_SECRET` and ignores the file
  (`lib/server/env.js:117`).
- **`API_SECRET` is used exactly as set, without trimming** (a known difference from Nightscout, which trims every
  environment value, `lib/server/env.js:37-39`). Only an empty value counts as missing. Leading or trailing
  spaces, tabs or a carriage return (an env file saved with CRLF line endings) become part of the secret, and
  clients that send the hash of the trimmed secret are refused. `API_SECRET_FILE` is the safer form.
- **`API_SECRET_FILE`** is read as UTF-8 and trimmed of whitespace and U+FEFF (a BOM), like JS `trim()`
  (`lib/server/env.js:251-256`); empty after trimming counts as missing. A missing, unreadable or non-UTF-8 file is
  a startup error. Nightscout records a boot error and runs without a secret (`lib/server/env.js:257-258`), and
  decodes invalid UTF-8 lossily.
- The Azure forms `CUSTOMCONNSTR_API_SECRET` and lower-case `api_secret` are not read (`lib/server/env.js:212-217`),
  and the process environment is not cleared (Nightscout deletes `API_SECRET`, `lib/server/env.js:127`).
- **Storage:** the database holds only HMAC-SHA256 tags, keyed with `T1SCOUT_PEPPER`, over the SHA-1 and SHA-512
  digests (table `api_secret`), never the secret or a plain digest (D2).
- **Matching** keeps auth-secret-006: the SHA-1 hex in any case or the SHA-512 hex in lower case; the plain secret is
  refused. The presented hex is decoded constant-time (`base16ct`) and its tag compared with `Mac::verify_slice`
  (constant-time), not `==`. The check reads nothing from the database per request.
- Compatibility cases for auth-secret-006…008 are recorded against Nightscout in a follow-up and stay pending for
  t1scout until `GET /api/v1/verifyauth` exists (#166).

t1scout access tokens (issue #146) add these, on top of the table and the lists above:

- **Format:** `<name prefix>-<32 lower-case hex>`, 128 bits from the OS random source. The prefix follows
  auth-token-003: the name lower-cased, everything but ASCII letters, digits and `_` removed (JS `\W` without the
  `u` flag), first 10 characters; it may be empty (`-<hex>`). Created on the host and shown once.
- **Storage:** table `token_secrets` holds HMAC-SHA256 tags, keyed with `T1SCOUT_PEPPER`, over the secret part
  (after the last `-`) and over the SHA-1 of the whole token (D2), never the token or a plain digest. A token
  without a row (imported before the migration issue adds theirs) never resolves.
- **Matching** (`?token=`, and the secret slot after the API secret, auth-secret-010): a value of exactly 40
  lower-case hex is looked up as the SHA-1 only. Otherwise the part after the last `-` (the whole value if there is
  none) is the secret part, looked up only when it is 32 characters. So the name part is ignored, as in Nightscout:
  a `token=` prefix (Nightguard puts `token=<token>` in the path of `/api/v2/authorization/request/`, so the rule keeps that form working once that route lands; a v1 `?token=token=<token>` resolves as a side effect), an old or different name prefix, and the bare 32-hex secret resolve. A 40-character
  raw token (7-character prefix) is not hex and takes the secret-part path. An upper-case SHA-1 is refused
  (**Keep**: Nightscout compares with a lower-case digest).
- **KD-89** No prefix matching: Nightscout also accepts any 16+ character prefix of the token's SHA-1 and 16–40 hex
  of its digest (auth-token-005). t1scout matches only the full secret part or the full SHA-1, because the stored
  tags are keyed hashes. The 32-character gate widens to 16 when the migration issue imports re-derived tokens.
- `Authorization: Bearer` is never looked up as an access token (auth-v1-003): a raw token there is 401 on v1 and
  `Bad access token or JWT` on v3, and a present Bearer still blocks `?token=`.
- **Cost and timing:** at most one indexed point lookup per presented value (UNIQUE tag index), one statement that
  also returns the permissions; none for a value of the wrong length. The tag is compared by equality in SQLite,
  not with `Mac::verify_slice`: it is an HMAC under a key held outside the database, so a caller cannot choose the
  compared bytes and the comparison timing reveals nothing usable. A presented value compared with one stored
  value (the API secret) still uses `verify_slice`.
- **Permissions** are exactly the union of the token's roles (D4). A token whose roles were all deleted resolves
  with no permissions (401 on every v1 route).
- **Revocation** deletes the token; its secret row and role assignments cascade. There is no cache, so the next
  request with it is refused, also when another process (the host command) revoked it (auth-token-008). Recorded
  limitation: a socket.io connection authenticated at CONNECT keeps its caller; revocation applies to the next
  request and the next CONNECT.
- **Audit:** creating a token writes `insert_token` plus one `assign_role` per role (target = role id) in one
  multi-row INSERT; revoking writes one `revoke_token` row. Host commands write with actor `system`.
- **Compatibility cases** by id: auth-token-001, -002 out of scope (MongoDB storage); -003 Change (derivation, table
  above); -004 KD-89 and the Change row; -005 applies, covered by router tests now, compat case with the v2 subjects
  API (M3-11), which the harness uses to create tokens; -006 the array rule (#141 list); -007 Change (D4); -008
  applies, router test revoking from a second connection pool, compat case at M3-11; -009 out of scope (v2 API).

## Decisions

Taken with the maintainer on 2026-12-19; recorded in the amendment to [ADR 0003](../adr/0003-auth-and-audit.md).
Principle: legacy API surfaces may be weaker than t1scout's own standard, but never weaker than Nightscout, and
legacy credentials are always visible in the UI and easy to replace.

- **D1. Credentials below our standard.** An imported 12–31 character secret, and every other imported credential
  that doesn't meet t1scout's standard, is accepted as **legacy** so that no device stops working on migration day.
  Legacy credentials expire **90 days** after migration, with notifications before the deadline; the migration
  screen says so clearly. Rotation is built in: create a replacement, and the old credential stays valid for a
  chosen overlap before it expires; "expire now" is available for compromised credentials. New secrets need 32+
  characters.
- **D2. Existing access tokens and secret storage.** The import re-derives every existing access token
  (auth-token-003) from the `API_SECRET` given at start and the subjects' `_id`s, and stores them as legacy (D1).
  The plain secret is kept in memory only for this and is never logged or stored. The database is the source of
  truth: `API_SECRET` / `API_SECRET_FILE` only bootstrap it on first start (the file form is recommended; the UI
  warns while the environment still holds the secret; a later, different value is logged and ignored). Only
  **keyed hashes** are stored: HMAC-SHA256 with a key kept outside the database, over the SHA-1 and SHA-512
  digests of the secret and over each legacy token and its SHA-1, so a database copy alone cannot authenticate.
  Recovery is a one-shot command on the host (`t1scout admin reset-secret`), audited; there is no reset switch in
  the environment. Failed attempts back off per client IP; an expired credential is answered like an invalid one
  (401). When the secret is rotated or expires, the UI lists tokens created with it for review.
- **D3. `accessToken` in `GET /api/v2/authorization/subjects`.** AAPS client control reads new and existing client
  tokens back from this list (`ClientTokens.kt:122`, `:151`, `:173` in `nightscout/AndroidAPS` @ `9c8787b`). So
  migrated tokens and tokens created through the v2 API are stored as a keyed hash (for verification) **plus** an
  AES-256-GCM encrypted copy (key outside the database), and `GET /subjects` returns them to callers with
  `admin:api:subjects:read`; every such read is audited. Tokens created in the t1scout UI are stored as keyed
  hashes only, shown once, and returned without `accessToken`. The keys are set by the operator as environment
  variables (`T1SCOUT_PEPPER`, `T1SCOUT_ENCRYPTION_KEY`, `T1SCOUT_JWT_KEY`; see
  [docker.md](../deploy/docker.md#keys)) and never stored in the data directory; backups must keep them (`.env`)
  separate from database backups.
- **D4. Default roles.** Nightscout adds its default roles to every token (`lib/authorization/index.js:261`;
  shipped default `readable` = `*:*:read`). t1scout has no default roles. Migration adds the source site's
  default roles (read from `settings.authDefaultRoles` in `status.json`, or asked for when importing a dump)
  to every migrated subject explicitly, marked "added during migration". For anonymous readers of a public source
  site, the migration screen offers follower tokens (recommended) or keeping public read on with a permanent
  warning. The permission model itself is decided in [ADR 0005](../adr/0005-roles-and-permissions.md) (#71).

## Unknowns

- U-auth-1: Endpoint-level container cases for auth-perm-001…003 and auth-perm-005 still to record.
- U-auth-2: Does any client send a truncated SHA-1 of an access token (it matches in Nightscout, auth-token-005)?
  Not seen in the surveyed clients. A token with a different name prefix is accepted since #146.
- U-auth-3 (settled by D3): What `GET /api/v2/authorization/subjects` should return for `accessToken` in t1scout, and whether
  AAPS client control reads it there (the AAPS survey lists the call, not the fields it reads).
- U-auth-4: Behaviour when `secret` or `api-secret` arrives as an array (`?secret[]=…`): `isApiKey` calls
  `toLowerCase` on it (`enclave:51`), which throws inside an `async` function; whether the request hangs or
  errors is untested.
- U-auth-5: With subjects stored but no API secret set, `findSubject` reads `accessTokenDigest` that was never
  derived (`auth/storage:286,386`); the effect of `?token=` on such an instance is untested.
- U-auth-6: Whether the published Nightscout Docker images are built from this `Dockerfile`, i.e. whether
  separate deployments really share a JWT signing key (auth-jwt-006). Affects only how a Nightscout JWT is
  treated on import (it never is: t1scout issues its own).
- U-auth-7: Exact `iat`/`exp` arithmetic for an exchanged JWT (`expiresIn: '8h'` → `exp = iat + 28800`) should be
  asserted by a case, since Juggluco and AAPS cache on `exp`.
