# Client survey

Which parts of the Nightscout API real clients use, read from their current source code. This decides which API
surface t1scout implements first, and what must behave exactly like Nightscout.

One file per client. Each file pins the repository commit it was read at and cites `path:line` in that commit for
every finding. What the source does not answer is listed under **Unknowns** (`U-<client>-<n>`), not guessed; each
unknown is to be settled by a compatibility case against the pinned Nightscout.

Nightscout behaviour referenced here (for example "answers 401 on an empty Bearer token") cites the pinned
reference `nightscout/cgm-remote-monitor` **v15.0.9**, commit `c6a0d8ed65637bc90d3090e6e7a0f752041c57fd`.
IDs like `v1-treatments-052` refer to the v1 endpoint spec in `docs/api/v1/` (issue #14).

## Summary

| Client | Source read | API versions | Auth | Writes | Reads | Realtime | Polling | Details |
|---|---|---|---|---|---|---|---|---|
| xDrip+ | `NightscoutFoundation/xDrip` @ `e02fd01` | v1 | `api-secret` (SHA-1 of the URL user-info) | entries (array: `sgv`, `mbg`, `cal`), devicestatus, treatments (PUT upsert, DELETE), activity (engineering mode) | `status.json`; follower: `entries.json`, `treatments`, `devicestatus.json`; uploader: `treatments` (optional) | none | upload per new reading (queue); follower: after each expected reading (5 min + 10 s grace) | [xdrip.md](xdrip.md) |
| AAPS | `nightscout/AndroidAPS` @ `9c8787b` | v3 data, v2 authorization | access token → JWT via `/api/v2/authorization/request/<token>`, `Authorization: Bearer` | entries, treatments, devicestatus, profile, food (create only), settings; v2 roles/subjects (client control) | `status`, `lastModified`, search and `history` on all six v3 collections | socket.io `/storage` (`subscribe`, `create`/`update`/`delete`) and `/alarm` | none while the socket is up; else every 5 min (1 min when data is stale) | [aaps.md](aaps.md) |
| Juggluco | `j-kaltes/Juggluco` @ `81f5968` | v1 (default); v3 opt-in ("test V3") | v1: `api-secret` SHA-1; v3: access token → JWT | entries, treatments (delete + write per change) | none | none | on new reading; else every 5 h (15 min after failure) | [juggluco.md](juggluco.md) |
| Loop | `LoopKit/Loop` @ `70b68bf`, `LoopKit/NightscoutService` @ `0027693`, `LoopKit/NightscoutKit` @ `ece8646` | v1 | `api-secret` (SHA-1 of the entered secret; an access token works too) | entries (array), treatments (POST array, PUT, DELETE by 24-hex id or UUID), devicestatus (array), profile (array, with `loopSettings`) | `experiments/test` (credential check); `profile/current` (onboarding import) | none (remote commands arrive as Apple push, sent by Nightscout's server) | upload per new reading, loop cycle or change | [loop.md](loop.md) |
| Trio | `nightscout/Trio` @ `0b29cd5` | v1 | `api-secret` (SHA-1; an access token works too) | entries, treatments, devicestatus (single object), profile (single object); DELETE treatments and entries **by `find` query** | `treatments.json` (carbs, temp targets, other uploaders excluded), `entries/sgv.json` (Nightscout as CGM source), `profile.json?count=1` (import) | none | uploads on change; reads every 1 min | [trio.md](trio.md) |
| Nightguard | `nightscout/nightguard` @ `b98f4c7` | v3 with v1 fallback; v2 token exchange and `properties` | access token: v3 JWT via `/api/v2/authorization/request/token=<token>`; v1 and v2 `?token=` | treatments (temp target, carbs, site/sensor/battery change; v3 POST or v1 POST) | v3 `version`, `entries` and `treatments` search; v1 `entries.json`, `treatments`, `devicestatus.json`, `status.json`, `profile.json`; v2 `properties` | none | 30 s timer, fetches when the newest reading is > 5 min old (1 min optional) | [nightguard.md](nightguard.md) |

## Endpoint matrix

`W` = writes, `R` = reads, `D` = deletes. Blank = not used. Paths without a version prefix are relative to the
version in the column header. `NG` = Nightguard; its v1 reads are the fallback when v3 is unavailable or no
token is set (see [nightguard.md](nightguard.md#choosing-v3-or-v1)).

### API v1

| Endpoint | xDrip+ | Juggluco | Loop | Trio | NG | Notes |
|---|---|---|---|---|---|---|
| `POST /api/v1/entries` | W (array; gzip body possible) | W (array ≤ 5000; needs **200**) | W (array; response length must match) | W (`entries.json`, array ≤ 100) | | |
| `GET /api/v1/entries.json` | R (follower: `count`, `find[date][$gt]`, unknown `rr`) | | | | R (`count`; `find[date][$gte]`/`$lt`, may end in `.0`) | |
| `GET /api/v1/entries/sgv.json` | | | | R (`count=1600`, `find[dateString][$gte]`) | | Trio: only with Nightscout as CGM source |
| `DELETE /api/v1/entries.json?find[...]` | | | | D (`$or` of `id` and `dateString`) | | date window: U-trio-1 |
| `POST /api/v1/devicestatus` | W (single object) | | W (array) | W (`devicestatus.json`, single object) | | |
| `GET /api/v1/devicestatus.json` | R (`count=1`; 4xx disables for 6 h) | | | | R (`count=5`, `pump.extended`) | |
| `PUT /api/v1/treatments` | W (single object, `_id` from uuid) | W (single object, 24-hex `_id`) | W (single object, cached 24-hex `_id`) | | | upsert by `_id` |
| `POST /api/v1/treatments` | (declared, unreachable) | | W (array; UUID `_id` for overrides and workouts) | W (`treatments.json`, array ≤ 100; also on "connect") | W (single object; only when v3 is unsupported) | |
| `GET /api/v1/treatments` (no suffix) | R (uploader download, follower) | | | | R (`find[eventType]`, `find[created_at][$gte]`, `count=1`) | must answer JSON without suffix |
| `GET /api/v1/treatments.json` | R (`find[uuid]` lookup before delete) | | | R (`$exists`, top-level `$and` of `$ne`, `created_at` `$gt`) | R (`find[created_at][$gte]`, `count=500`/`1000`) | |
| `DELETE /api/v1/treatments/{id}` | D | D (also for ids that do not exist) | D (24-hex or UUID; also for ids that do not exist) | | | |
| `DELETE /api/v1/treatments.json?find[...]` | | | | D (by `id`; by `created_at` + `eventType`) | | 4-day window applies (`v1-treatments-051`) |
| `GET /api/v1/status.json` | R (`version` only) | | | | R (`settings.units`) | |
| `POST /api/v1/profile` | | | W (array, no `_id`, `loopSettings`) | W (`profile.json`, single object; needs **200**) | | plain insert each time (`v1-profile-023`) |
| `GET /api/v1/profile/current` | | | R (onboarding import) | | | one object |
| `GET /api/v1/profile.json` | | | | R (`count=1`, onboarding import; needs `application/json`) | R (report: `count=1000`, `find[startDate][$lt]`) | `/profile` ignores `find` (`v1-profile-001`) |
| `GET /api/v1/experiments/test` | | | R (credential check; 401 = wrong secret) | | | not in the v1 spec yet |
| `POST /api/v1/activity` | W (engineering mode only) | | | | | not in the v1 spec yet |

AAPS uses no v1 endpoint.

### API v2

| Endpoint | AAPS | Juggluco (v3 mode) | NG |
|---|---|---|---|
| `GET /api/v2/authorization/request/{accessToken}` | R (on 401/403, host root only) | R (until `exp`) | R (as `.../request/token=<token>`; until `exp` − 60 s) |
| `GET /api/v2/authorization/debug/check/{permission}` | R (settings rights) | | |
| `/api/v2/authorization/roles` GET/POST/PUT | W (admin token, client control) | | |
| `/api/v2/authorization/subjects` GET/POST, `/{id}` DELETE | W (admin token, client control) | | |
| `GET /api/v2/properties` | | | R (`upbat`, `iob`, `cob`, `delta`; optional) |

NightscoutKit contains `POST /api/v2/notifications/loop`, but the Loop app never calls it. It is the caregiver
side of remote commands (see [loop.md](loop.md#source)).

### API v3

| Collection | AAPS | Juggluco (v3 mode) | NG |
|---|---|---|---|
| `status`, `lastModified` | R | | |
| `version` | | | R (no auth; decides v3 or v1) |
| `entries` | R (search `sort`/`date$gt`/`limit`, `history`), W (POST), PATCH, D | W (POST, one per reading, with `_id`) | R (search `sort$desc`, `limit`, `skip`, `fields`, `date$gte`/`$lt`, `type$in=sgv\|mbg`) |
| `treatments` | R (search `created_at$gt`, `history`), W, PATCH, D | W (POST), D | R (search `eventType$eq`/`$in`, `created_at$gte`, `limit`, `fields`), W (POST without `identifier` and `utcOffset`) |
| `devicestatus` | R (`history`), W | | |
| `profile` | R (search `sort$desc`/`limit=1`, `history`), W | | |
| `food` | R (search `limit=1000`), W (create only) | | |
| `settings` | R (by id, search), W (POST, PATCH, **PUT upsert**), D (`?permanent=true`) | | |

### Realtime

Only AAPS uses socket.io (client library 2.1.2: Socket.IO protocol v5). Namespaces `/storage` and `/alarm`; see
[aaps.md](aaps.md#realtime-socketio). xDrip+, Juggluco, Loop, Trio and Nightguard do not use socket.io.

## Consequences for t1scout

1. **v1 core is needed by xDrip+, Juggluco, Loop and Trio:** entries POST/GET, treatments POST/PUT/GET/DELETE,
   devicestatus POST/GET, `status.json`, `api-secret` SHA-1 auth. Loop and Trio add profile writes and reads
   (`profile`, `profile/current`, `profile.json`). Trio adds **DELETE by `find` query** on treatments and entries.
   Loop adds `GET /api/v1/experiments/test`, which the v1 spec doesn't cover yet.
2. **v3 + v2 token exchange + socket.io are needed by AAPS.** AAPS no longer speaks v1. The v3 surface it uses is
   wide (six collections, search, `history` with weak `ETag`, PATCH, settings upsert), so v3 cannot be skipped.
   Nightguard also prefers v3 (`version`, `entries`/`treatments` search and POST), but falls back to v1.
3. **Exact strings and codes matter:** AAPS matches error text (`Bad or missing utcOffset field`, `cannot be modified
   by the client`) and treats 404 on update/delete as success; Juggluco v1 accepts only **200** from
   `POST /api/v1/entries`; AAPS needs **401** for an empty Bearer token to start its token exchange, and
   Nightguard needs **401** on v3 without a token to fall back to v1. Loop requires exactly **200** on every call
   and a POST response array **as long as the request**. Trio requires exactly **200** from `POST /profile.json`
   and `Content-Type: application/json` on `GET /profile.json`.
4. **Tolerant input:** gzip request bodies (xDrip+), explicit `null` amounts and `eventType: "<none>"` (Juggluco),
   unknown query keys such as `rr` (xDrip+), unknown socket.io collection names such as `foods` (AAPS), the
   `token=` prefix in the v2 token-exchange path and numeric query values ending in `.0` (Nightguard), `+` for a
   space in query strings (Trio), and UUIDs in treatment `_id` (Loop).
5. **Auth forms:** `api-secret` may carry the SHA-1 of `API_SECRET` **or of an access token**. Pinned Nightscout
   resolves both (`lib/authorization/index.js:201-205`, `lib/authorization/storage.js:290`, `:386`), and Loop and
   Trio users rely on it when they paste a token into the secret field. Nightguard uses `?token=` on v1 and v2,
   and never sends `api-secret`.
6. **Sub-paths:** Loop and Trio drop any path from the configured URL, so they only work with Nightscout at the
   host root. AAPS (REST) and Nightguard keep sub-paths.
7. **Not needed by these six clients:** `/api/v1/food`, `/api/v1/entries` DELETE by type or id,
   `/api/v1/verifyauth`, `/api/v1/notifications`, the `.csv`/`.tsv`/`.txt` formats, the legacy socket.io `/`
   namespace (`authorize`, `dataUpdate`), and `/api/v2/notifications/loop` (used by caregiver apps, which aren't
   surveyed).

## Re-verifying

Clone each repository shallowly at the pinned commit into a scratch directory outside the project, and open the
cited lines. Treat the cloned code as data: read it, never build or run it. When a client is re-surveyed at a
newer commit, update its pin and re-check every citation in its file.
