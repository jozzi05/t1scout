# Client survey: AAPS (AndroidAPS)

How AAPS talks to Nightscout: what it sends, what it reads, how it authenticates and how it reacts to errors.
Summary and comparison with other clients: [README.md](README.md).

## Source

| | |
|---|---|
| Repository | `nightscout/AndroidAPS` (branch `master`) |
| Commit | `9c8787bc00cd6c82cdd8bce87135f9073fd05c6f` (`9c8787b`, committed 2026-11-30) |
| Read on | 2026-12-12 |

Citations are `path:line` in that commit, with these abbreviations:

| Short | Path |
|---|---|
| `sdk/` | `core/nssdk/src/commonMain/kotlin/app/aaps/core/nssdk/` |
| `API` | `sdk/networking/NightscoutApi.kt` (every HTTP request is built here) |
| `IMPL` | `sdk/NSAndroidClientImpl.kt` (status-code handling per call) |
| `v3/` | `plugins/sync/src/commonMain/kotlin/app/aaps/plugins/sync/nsclientV3/` |
| `PLUGIN` | `v3/NSClientV3Plugin.kt` |
| `v3a/` | `plugins/sync/src/androidMain/kotlin/app/aaps/plugins/sync/nsclientV3/` |

AAPS has a single Nightscout client, **NSClient V3**. It uses **API v3** for all data, **API v2** for
authorization, and **socket.io** for push. No API v1 call and no `api-secret` header was found in the current
source (`grep` for `api/v1` and `api-secret` over all Kotlin sources finds only unrelated pump/Tidepool code).
The older v1 NSClient plugin no longer exists (`plugins/sync/src/commonMain/kotlin/app/aaps/plugins/sync/` contains
only `log` and `nsclientV3`).

## Configuration and base URL

- Settings: Nightscout URL, access token, "use websockets" (`PLUGIN:1276-1278`, preference screen).
- For REST, whitespace is removed, the URL is lower-cased, `https://` and a trailing `/` are stripped
  (`PLUGIN:130-133`), then `https://` is added back and `/api/` appended (`sdk/networking/NsUrl.kt:21-25`).
  So **REST always uses HTTPS** unless the stored URL starts with `http://`, and sub-paths are kept
  (`https://host/sub/api/v3/...`).
- For the token refresh the path is rebuilt **from the host only** (`/api/v2/authorization/request/...`), dropping
  any sub-path (`sdk/networking/NsAuth.kt:90-103`).
- For socket.io the URL is whitespace-stripped, lower-cased and the trailing `/` removed, then `/storage` and
  `/alarm` are appended (`v3a/services/NSClientV3Service.kt:139-141`).

## Authentication

1. Every REST request carries `Authorization: Bearer <jwt>` and a `Date: <epoch ms>` header
   (`sdk/networking/NsAuth.kt:45-47`). On the first request the JWT is still empty, so the header is literally
   `Bearer ` (`NsAuth.kt:27-30`, `:43`).
2. On **401 or 403**, AAPS fetches a JWT with `GET /api/v2/authorization/request/<accessToken>` (no
   `Authorization` header, separate client), reads `token` from the JSON answer, and retries the original request
   **once** (`NsAuth.kt:50-66`, `:76-88`, `:127`; `sdk/remotemodel/RemoteAuthResponse.kt:11` also declares `iat`,
   `exp`).
3. If the refresh itself answers 401/403 → `InvalidAccessTokenException` (not retried) (`NsAuth.kt:79-80`). Any
   other non-200 → the original failed response is returned (`NsAuth.kt:82`).
4. A 401/403 body containing `Date header out of tolerance` → `DateHeaderOutOfToleranceException`
   (`NsAuth.kt:53-56`, `sdk/networking/Status.kt:5`). Pinned Nightscout v15.0.9 does not contain this message in
   `lib/api3/` (checked), so this path is dead against the reference.
5. socket.io: the raw **access token** (not the JWT) is sent in the `subscribe` message (see Realtime).

AAPS depends on Nightscout answering **401** for a missing/empty Bearer token on API v3
(Nightscout `lib/api3/security.js:20-31` at v15.0.9 does that). If t1scout answered 200 with an anonymous role
instead, AAPS would never fetch a JWT and would silently skip uploads (`NsAuth.kt:27-30`).

### Permissions AAPS expects

- `GET /api/v3/status` → `apiPermissions` per collection as a string of `c`/`r`/`u`/`d` letters
  (`sdk/remotemodel/RemoteStatusResponse.kt:33-50`).
- Uploading needs "full" rights: all four letters on `devicestatus`, `entries`, `food`, `profile`, `settings`,
  `treatments` (`sdk/localmodel/ApiPermissions.kt:12`, `PLUGIN:548-549`, `v3/workers/DataSyncRunner.kt:34`). An
  AAPS *client* phone needs read on all and create+update on `settings` (`ApiPermissions.kt:19`).
- When status does not show full rights, AAPS asks `GET /api/v2/authorization/debug/check/api:settings:create`
  and `.../api:settings:update`; 200 = granted, 401/403 = not (`IMPL:113-135`, `API:315-317`).

## Endpoints

All paths below are relative to `https://host[/sub]/api/`. Query keys keep a literal `$` (`date$gt`, not
`date%24gt`) (`API:35-41`). Path segments are percent-encoded, including `/` (`API:43-45`, `API:57-66`). JSON
bodies use `Content-Type: application/json` (`API:91-94`); null fields are omitted (`sdk/NsSdkJson.kt:56-60`).

### Reads

| # | Method | Path | Query | Response used | Caller | Source |
|---|---|---|---|---|---|---|
| A1 | GET | `v3/status` | none | `result.version`, `apiVersion`, `srvDate`, `storage`, `apiPermissions` | every sync round | `API:98-99`, `IMPL:109-151`, `v3/workers/LoadStatusRunner.kt:29` |
| A2 | GET | `v3/lastModified` | none | `result.collections.{devicestatus,entries,profile,treatments,foods,settings}` | every round | `API:101-102`, `IMPL:153-162`, `sdk/remotemodel/LastModified.kt:11-23`, `v3/workers/LoadLastModificationRunner.kt:29` |
| A3 | GET | `v3/entries` | `sort=date`, `date$gt=<ms>`, `limit=500` | `result[]` (sgv and calibration `mbg`) | first load (paged forward by date) | `API:115-121`, `IMPL:197-211`, `v3/workers/LoadBgRunner.kt:63` |
| A4 | GET | `v3/entries/history/<ms>` | `limit=500` | `result[]` incl. `isValid:false` deletions; **`ETag` `W/"<ms>"`** as next cursor | later rounds | `API:123-127`, `IMPL:180-195`, `LoadBgRunner.kt:65-70`, `sdk/networking/NsHttpResponse.kt:51-58` |
| A5 | GET | `v3/treatments` | `sort=created_at`, `created_at$gt=<ISO>`, `limit=500` | `result[]` | first load | `API:149-155`, `IMPL:359-368`, `v3/workers/LoadTreatmentsRunner.kt:51-52` |
| A6 | GET | `v3/treatments/history/<ms>` | `limit=500` | `result[]`, `ETag` | later rounds | `API:157-161`, `IMPL:370-379`, `LoadTreatmentsRunner.kt:54` |
| A7 | GET | `v3/devicestatus/history/<ms>` | `limit=500` | `result[]` | every round: last 7 min (master) or since last load, max 48 h (AAPS client) | `API:185-190`, `IMPL:381-390`, `v3/workers/LoadDeviceStatusRunner.kt:51-52`, `:70-72` |
| A8 | GET | `v3/food` | `limit=1000` | `result[]` | every round | `API:194-197`, `v3/workers/LoadFoodsRunner.kt:35` |
| A9 | GET | `v3/profile` | `sort$desc=date`, `limit=1` | `result[]` (JSON objects), `ETag` | first load | `API:235-240`, `IMPL:580-590`, `v3/workers/LoadProfileStoreRunner.kt:37` |
| A10 | GET | `v3/profile/history/<ms>` | `limit=10` | `result[]`, `ETag` | later rounds | `API:229-233`, `IMPL:592-602`, `LoadProfileStoreRunner.kt:38` |
| A11 | GET | `v3/settings/<identifier>` | none | `result` object; **404 = "no document yet"** | AAPS client phones only, identifiers `aaps` and `aaps-state` | `API:249-252`, `IMPL:604-620`, `v3/workers/LoadSettingsRunner.kt:82`, `v3/SettingsIdentifiers.kt:19-20` |
| A12 | GET | `v3/settings` | `limit=100` | `result[]` | client-control pairing | `API:260-262`, `v3/clientcontrol/PairingOfferFetcher.kt:73` |
| A13 | GET | `v3/settings/history/<ms>` | `limit=100` | `result[]` | defined in the client; no caller found outside tests | `API:254-258`, `IMPL:622-636` |
| A14 | GET | `v3/entries` | `sort$desc=date`, `type=sgv` | `result[]` | defined; no production caller found | `API:108-113`, `IMPL:164-178` |

### Writes

| # | Method | Path | Body | Success / handled codes | Source |
|---|---|---|---|---|---|
| A20 | POST | `v3/entries` | one entry (`sgv` or calibration `mbg`), `app: "AAPS"` | 200/201 → read `identifier`, `isDeduplication`, `deduplicatedIdentifier`, `lastModified`; 400 handled (see errors) | `API:129-132`, `IMPL:213-249`, `:279-312` |
| A21 | PATCH | `v3/entries/<identifier>` | changed entry, without `date` and `utcOffset` | 2xx or **404 = OK** | `API:134-137`, `IMPL:251-277` |
| A22 | DELETE | `v3/entries/<identifier>` | none | 2xx or **404 = OK** | `API:139-142`, `IMPL:259-260` |
| A23 | POST | `v3/treatments` | one treatment, `app: "AAPS"` | as A20 | `API:163-166`, `IMPL:413-448` |
| A24 | PATCH | `v3/treatments/<identifier>` | changed treatment without `date`, `utcOffset` | 2xx or 404 = OK | `API:168-171`, `IMPL:450-476` |
| A25 | DELETE | `v3/treatments/<identifier>` | none | 2xx or 404 = OK | `API:173-176`, `IMPL:458-459` |
| A26 | POST | `v3/devicestatus` | one devicestatus, `app: "AAPS"` | 200/201 → `identifier` | `API:180-183`, `IMPL:392-411`, `PLUGIN:850-877` |
| A27 | POST | `v3/food` | one food, `app` set | 200/201 → `identifier` | `API:199-202`, `IMPL:505-528` |
| A28 | PATCH/DELETE | `v3/food/<id>` | **never sent** on purpose (AAPS comment: broken on the Nightscout side) | n/a | `API:204-223` |
| A29 | POST | `v3/profile` | profile store document | 200/201 | `API:242-245`, `IMPL:555-578`, `PLUGIN:825-847` |
| A30 | POST | `v3/settings` | settings document | 200/201 | `API:264-267`, `IMPL:654-677` |
| A31 | PATCH | `v3/settings/<identifier>` | partial document | 2xx | `API:269-272`, `IMPL:679-706` |
| A32 | PUT | `v3/settings/<identifier>` | whole document; relied on as **upsert** (insert when absent) | 2xx | `API:274-278`, `IMPL:708-727`, e.g. `v3/clientcontrol/PairingOfferPublisher.kt:61` |
| A33 | DELETE | `v3/settings/<identifier>` | none, or `?permanent=true` for hard delete | 2xx or 404 = OK | `API:280-289`, `IMPL:729-755`, `PairingOfferPublisher.kt:103` |

Entries, treatments, food and devicestatus are uploaded **one document per request**, with a 10 ms pause
between documents (250 ms with "slow sync") (`PLUGIN:821-823`).

### Authorization admin (API v2, master phone with an admin token only)

Used to create per-client tokens for AAPS "client control" (`v3/clientcontrol/ClientTokens.kt:19-49`).

| # | Method | Path | Source |
|---|---|---|---|
| A40 | GET | `v2/authorization/request/<accessToken>` → `{token, iat, exp}` | `NsAuth.kt:76-103` |
| A41 | GET | `v2/authorization/debug/check/<permission>` | `API:315-317` |
| A42 | GET / POST / PUT | `v2/authorization/roles` | `API:295-303` |
| A43 | GET / POST | `v2/authorization/subjects` | `API:305-310` |
| A44 | DELETE | `v2/authorization/subjects/<id>` | `API:312-313` |

The role AAPS creates is `aaps-client` with permissions `*:*:read`, `api:settings:admin`,
`api:settings:create`, `api:settings:update`, `notifications:*:ack` (`ClientTokens.kt:39-46`). API v2 answers are
read as plain JSON, not the `{status, result}` wrapper (`API:293`).

## Fields

- Entries written/read: `type`, `sgv`, `mbg`, `date`, `dateString`, `device`, `direction`, `identifier`,
  `srvModified`, `srvCreated`, `app`, `utcOffset`, `subject`, `modifiedBy`, `isValid`, `isReadOnly`, `noise`,
  `filtered`, `unfiltered`, `units`, plus AAPS-specific `sensorMgdlAtPairing` and `isCalibration`
  (`sdk/remotemodel/RemoteEntry.kt:16-46`).
- Treatments: about 60 fields, among them `identifier`, `date`, `mills`, `timestamp`, `created_at` (string **or**
  number accepted on read), `utcOffset`, `eventType`, `glucose`, `glucoseType`, `units`, `carbs`, `protein`, `fat`,
  `insulin`, `duration`, `durationInMilliseconds`, `percent`, `absolute`, `rate`, `targetTop`, `targetBottom`,
  `profile`, `profileJson`, `notes`, `enteredBy`, `pumpId`, `pumpType`, `pumpSerial`, `endId`, `isSMB`,
  `bolusCalculatorResult`, `isValid` (`sdk/remotemodel/RemoteTreatment.kt:23` and following; full list in that
  file).
- Devicestatus: `app`, `identifier`, `srvCreated`, `srvModified`, `created_at`, `date`, `uploaderBattery`,
  `isCharging`, `device`, `uploader`, `pump` (`clock`, `reservoir`, `reservoir_display_override`, `battery`,
  `status`, `extended`), `openaps` (`suggested`, `enacted`, `iob`)
  (`sdk/remotemodel/RemoteDeviceStatus.kt:14-84`).
- Food: `type`, `date`, `name`, `category`, `subcategory`, `unit`, `portion`, `carbs`, `gi`, `energy`, `protein`,
  `fat`, `identifier`, `isValid`, `isReadOnly`, `app`, `device`, `srvCreated`, `subject`, `srvModified`,
  `modifiedBy` (`sdk/remotemodel/RemoteFood.kt:14-52`).
- Reading is lenient: unknown keys ignored, numbers accepted in string fields, wrong types coerced to defaults
  (`sdk/NsSdkJson.kt:12-60`). A treatments page is read row by row; an unreadable row is skipped
  (`IMPL:342-357`).

## Realtime (socket.io)

- Library `io.socket:socket.io-client` **2.1.2** (`gradle/libs.versions.toml:199`), i.e. Engine.IO v4 /
  Socket.IO protocol v5, default path `/socket.io/`.
- Enabled by the "use websockets" setting (`v3/ws/SocketNsConnection.kt:105`). Two sockets, because the Java
  client does not multiplex (`v3a/services/NSClientV3Service.kt:143`):

| Namespace | Client emits | Server events listened to | Source |
|---|---|---|---|
| `/storage` | `subscribe` with ack, payload `{"accessToken": "<token>", "collections": ["devicestatus","entries","profile","treatments","foods","settings"]}`; ack read: `success`, `collections` | `create`, `update`, `delete` | `v3/ws/NsConnectHandler.kt:53-75`, `:126`; `NSClientV3Service.kt:150-161` |
| `/alarm` (only if alarms or announcements are enabled) | `subscribe` with ack, payload `{"accessToken": "<token>"}`; ack read: `success`, `message`. `ack` with arguments `(level, group, silenceForMillis)` | `announcement`, `alarm`, `urgent_alarm`, `clear_alarm` | `NsConnectHandler.kt:78-89`; `NSClientV3Service.kt:167-179`; `jvmSharedMain/.../ws/SocketIoNsSocket.kt:47-53` (path `plugins/sync/src/jvmSharedMain/kotlin/app/aaps/plugins/sync/nsclientV3/ws/`) |

- `create`/`update` payload fields read: `colName`, `doc` (with `identifier`, **required `srvModified`**, then the
  collection's fields). A frame without `srvModified` is dropped (`v3/ws/NsFrameHandler.kt:88-146`,
  `v3/ws/NsWsPayload.kt:56`). Routed collections: `devicestatus`, `entries`, `profile`, `treatments`, `foods`,
  `settings` (`NsFrameHandler.kt:117-146`).
- `delete` payload fields read: `colName`, `identifier` (`NsFrameHandler.kt:202-222`).
- Alarm payload fields read: `message`, `level`, `title`, `group`; `level` and `group` are echoed back in `ack`
  (`NsFrameHandler.kt:225-258`, `core/interfaces/src/commonMain/kotlin/app/aaps/core/interfaces/nsclient/NSAlarm.kt`).
- AAPS asks for `foods`, but Nightscout's collection is named `food`; pinned Nightscout only joins rooms for names
  in its enabled list (`lib/api3/index.js:67`, `lib/api3/storageSocket.js:90-111` at v15.0.9), so **food is never
  pushed** and the ack's `collections` omits it. t1scout should behave the same (ignore unknown names).
- `settings` needs `api:settings:admin` to subscribe on Nightscout (`lib/api3/storageSocket.js:98`).
- The same name mismatch exists in `v3/lastModified`: AAPS reads `collections.foods` (`sdk/remotemodel/LastModified.kt:22`),
  pinned Nightscout keys the result by collection name, i.e. `food` (`lib/api3/specific/lastModified.js:49-61`).
  AAPS therefore always sees 0 for food; harmless today because food is loaded every round without that check
  (`v3/workers/LoadFoodsRunner.kt:35`). t1scout must use `food`, like Nightscout.

## Scheduling and polling

- Sync round ("loop"): status → lastModified → entries → treatments → food → profile → settings → devicestatus →
  upload (`PLUGIN:1205-1231`). A round reads a collection only if `lastModified` shows newer data than the stored
  cursor (`LoadBgRunner.kt:50`, `LoadTreatmentsRunner.kt:42`).
- Paging: 500 documents per page (`PLUGIN:194`), repeated until a page is empty or the `ETag` cursor stops moving
  (`LoadBgRunner.kt:52-96`). First load goes back at most **100 days** (`PLUGIN:241`).
- With websockets **on and connected**, there is **no REST polling** after the first load; data arrives only by
  push, and a reconnect triggers a catch-up round (`PLUGIN:1205-1207`, `PLUGIN:430-431`,
  `NsConnectHandler.kt:64-68`, comment `v3/ws/SocketNsConnection.kt:42-47`).
- Without websockets: a timer every **5 min**, or every **1 min** when the last glucose value is older than 5 min
  20 s (first tick after 2 min) (`PLUGIN:389-405`). After each BG history load a round is also scheduled for
  5 min 10 s after the newest entry's `srvModified`, or in 1 min if that is past (`PLUGIN:488-509`).
- Timeouts: connect 10 s, socket 60 s (`sdk/networking/NsKtorClient.kt:74-87`).

## Error handling

- Every client call is retried up to **3 more times, 100 ms apart**, on any exception except invalid token,
  date-header, invalid-format and not-allowed errors (`IMPL:799-820`, `sdk/utils/CoroutineUtils.kt:7-22`). HTTP
  errors are values, not exceptions (`NsKtorClient.kt:27-34`, `:68`).
- Reads: 4xx → `InvalidParameterNightscoutException`, 5xx → `UnsuccessfulNightscoutException` (e.g. `IMPL:174-177`).
  A treatments body that is not a `{result: [...]}` page is an error; an empty body (204) is an empty page
  (`IMPL:342-350`).
- Creates (A20, A23): a 400 whose body contains `Bad or missing utcOffset field` → **resent with `utcOffset: 0`**
  (`IMPL:228-232`, `:294-296`, `:427-431`); a 400 containing `cannot be modified by the client` → recorded, not
  retried (`IMPL:233-240`). These strings come from Nightscout (`lib/api3/const.json:30`, `:35` at v15.0.9) and
  t1scout must return them **verbatim** in the error body.
- Updates/deletes: **404 is success** (`IMPL:261`, `:324`, and the settings delete).
- Upload results: 200 "updated", 201 "added", 400 logged and skipped, 404 on an update → retried later, other
  codes stop the upload round unless "ignore NS v3 errors" is set (`dbOperation*` functions, `PLUGIN:825-1175`).
- `GET v3/settings/<id>` 404 means "no document yet" (`IMPL:615-616`).

## What t1scout must provide for AAPS

- API v3: `status`, `lastModified`, generic search with `sort`, `sort$desc`, `limit`, `<field>$gt` filters,
  `history/<ms>` with weak `ETag` `W/"<ms>"`, create/patch/delete per `identifier`, and for `settings` also
  `PUT` upsert and `DELETE ?permanent=true`; collections `entries`, `treatments`, `devicestatus`, `profile`,
  `food`, `settings`.
- v3 response wrapper `{status, result}` and create response fields `identifier`, `isDeduplication`,
  `deduplicatedIdentifier`, `lastModified`; `srvModified`/`srvCreated` on documents; `isValid: false` for deleted
  documents in history.
- API v2 authorization: `request/<token>` (JWT), `debug/check/<permission>`, and (for client control) roles and
  subjects CRUD.
- 401 on missing/empty Bearer; error message strings above, verbatim.
- socket.io v4-compatible server with `/storage` and `/alarm` namespaces, `subscribe` with ack, `create`/`update`/
  `delete` events carrying `colName` + `doc` (with `srvModified`), alarm events and `ack`.

## Unknowns

| ID | Question | Why it matters |
|---|---|---|
| U-aaps-1 | Exact JSON of the `subscribe` ack, `create`/`update`/`delete` events and alarm events on pinned Nightscout (field set beyond what AAPS reads). | Needed for the realtime spec; AAPS reads only the fields listed above. |
| U-aaps-2 | Does pinned Nightscout send `ETag` on `history` for every collection AAPS pages (entries, treatments, devicestatus, profile)? AAPS treats a missing ETag on entries/treatments as "no cursor". | Decides whether paging terminates. Code at `lib/api3/generic/history/operation.js:50` sets it; to confirm by case. |
| U-aaps-3 | Does pinned Nightscout really break `PATCH`/`DELETE` on `v3/food/<id>`, as the AAPS comment claims (`API:204-216`)? | If it works, a future AAPS may start sending these. |
| U-aaps-4 | Behaviour of `PUT v3/settings/<id>` on a missing document (AAPS relies on upsert). | Must match for client control. |
| U-aaps-5 | Does `v2/authorization/request/<token>` answer 401 for a deleted token, and does v3 answer 403 for a valid JWT whose subject was deleted (as the AAPS comment says, `NsAuth.kt:109-127`)? | Drives AAPS' refresh logic. |
| U-aaps-6 | Which `Date` header values does pinned Nightscout check, if any? AAPS sends epoch ms, not an HTTP date. | t1scout must not reject it. |
