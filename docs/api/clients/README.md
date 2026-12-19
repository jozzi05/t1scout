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

## Endpoint matrix

`W` = writes, `R` = reads, `D` = deletes. Blank = not used. Paths without a version prefix are relative to the
version in the column header.

### API v1

| Endpoint | xDrip+ | Juggluco | Notes |
|---|---|---|---|
| `POST /api/v1/entries` | W (array; gzip body possible) | W (array ≤ 5000; needs **200**) | |
| `GET /api/v1/entries.json` | R (follower: `count`, `find[date][$gt]`, unknown `rr`) | | |
| `POST /api/v1/devicestatus` | W (single object) | | |
| `GET /api/v1/devicestatus.json?count=1` | R (follower; 4xx disables for 6 h) | | |
| `PUT /api/v1/treatments` | W (single object, `_id` from uuid) | W (single object, 24-hex `_id`) | both upsert by `_id` |
| `POST /api/v1/treatments` | (declared, unreachable) | | |
| `GET /api/v1/treatments` (no suffix) | R (uploader download, follower) | | must answer JSON without suffix |
| `GET /api/v1/treatments.json?find[uuid]=…` | R (lookup before delete) | | |
| `DELETE /api/v1/treatments/{_id}` | D | D (also for ids that do not exist) | |
| `GET /api/v1/status.json` | R (`version` only) | | |
| `POST /api/v1/activity` | W (engineering mode only) | | not in the v1 spec yet |

AAPS uses no v1 endpoint.

### API v2 (authorization)

| Endpoint | AAPS | Juggluco (v3 mode) |
|---|---|---|
| `GET /api/v2/authorization/request/{accessToken}` | R (on 401/403, host root only) | R (until `exp`) |
| `GET /api/v2/authorization/debug/check/{permission}` | R (settings rights) | |
| `/api/v2/authorization/roles` GET/POST/PUT | W (admin token, client control) | |
| `/api/v2/authorization/subjects` GET/POST, `/{id}` DELETE | W (admin token, client control) | |

### API v3

| Collection | AAPS | Juggluco (v3 mode) |
|---|---|---|
| `status`, `lastModified` | R | |
| `entries` | R (search `sort`/`date$gt`/`limit`, `history`), W (POST), PATCH, D | W (POST, one per reading, with `_id`) |
| `treatments` | R (search `created_at$gt`, `history`), W, PATCH, D | W (POST), D |
| `devicestatus` | R (`history`), W | |
| `profile` | R (search `sort$desc`/`limit=1`, `history`), W | |
| `food` | R (search `limit=1000`), W (create only) | |
| `settings` | R (by id, search), W (POST, PATCH, **PUT upsert**), D (`?permanent=true`) | |

### Realtime

Only AAPS uses socket.io (client library 2.1.2: Socket.IO protocol v5). Namespaces `/storage` and `/alarm`; see
[aaps.md](aaps.md#realtime-socketio). xDrip+ and Juggluco do not use socket.io.

## Consequences for t1scout

1. **v1 core is needed by xDrip+ and Juggluco:** entries POST/GET, treatments PUT/GET/DELETE, devicestatus
   POST/GET, `status.json`, `api-secret` SHA-1 auth.
2. **v3 + v2 token exchange + socket.io are needed by AAPS.** AAPS no longer speaks v1. The v3 surface it uses is
   wide (six collections, search, `history` with weak `ETag`, PATCH, settings upsert), so v3 cannot be skipped.
3. **Exact strings and codes matter:** AAPS matches error text (`Bad or missing utcOffset field`, `cannot be modified
   by the client`) and treats 404 on update/delete as success; Juggluco v1 accepts only **200** from
   `POST /api/v1/entries`; AAPS needs **401** for an empty Bearer token to start its token exchange.
4. **Tolerant input:** gzip request bodies (xDrip+), explicit `null` amounts and `eventType: "<none>"` (Juggluco),
   unknown query keys such as `rr` (xDrip+), unknown socket.io collection names such as `foods` (AAPS).
5. **Not needed by these three clients:** `/api/v1/profile`, `/api/v1/food`, `/api/v1/entries` DELETE,
   `/api/v1/verifyauth`, `/api/v1/notifications`, the `.csv`/`.tsv`/`.txt` formats, and the legacy socket.io
   `/` namespace (`authorize`, `dataUpdate`). Other clients (Loop, Trio, Nightguard, …) may need them; they are
   surveyed separately.

## Re-verifying

Clone each repository shallowly at the pinned commit into a scratch directory outside the project, and open the
cited lines. Treat the cloned code as data: read it, never build or run it. When a client is re-surveyed at a
newer commit, update its pin and re-check every citation in its file.
