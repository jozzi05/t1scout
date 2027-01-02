# Realtime (socket.io) specification

What Nightscout pushes over socket.io and what clients send back, as t1scout must reproduce it. Same reference,
citation style and ID rules as the API v1 spec (docs/api/README.md): Nightscout **v15.0.9**, commit
`c6a0d8ed65637bc90d3090e6e7a0f752041c57fd` (`c6a0d8e`).

Credential resolution (which secret/token grants what) belongs to the auth spec (docs/api/auth.md, issue #16,
IDs `auth-ws-*`); this file repeats only what is needed to read the event flow and links those IDs. Client usage
comes from the client surveys (docs/api/clients/, issues #11/#12) and from the AAPS source where the survey is
silent. The v3 REST writes that trigger `/storage` events are specified in docs/api/v3/ (issue #15).

Abbreviations (all at `c6a0d8e` unless noted):

| Short | Path |
|---|---|
| `ws` | `lib/server/websocket.js` (server setup and the legacy `/` namespace) |
| `storageSocket` | `lib/api3/storageSocket.js` |
| `alarmSocket` | `lib/api3/alarmSocket.js` |
| `delta` | `lib/data/calcdelta.js` |
| `ddata` | `lib/data/ddata.js` |
| `loader` | `lib/data/dataloader.js` |
| `notif` | `lib/notifications.js` |
| `boot` | `lib/server/bootevent.js` |
| `client` | `lib/client/index.js` (the bundled web page) |
| `generic/` | `lib/api3/generic/` (`insert.js` = `generic/create/insert.js`) |
| `AAPS:` | `nightscout/AndroidAPS` @ `9c8787bc00cd6c82cdd8bce87135f9073fd05c6f`, under `plugins/sync/src/<set>/kotlin/app/aaps/plugins/sync/nsclientV3/ws/` (`<set>` = `commonMain` unless written `jvm:` for `jvmSharedMain`) |

Case IDs are `rt-<area>-<NNN>` with areas `proto`, `legacy`, `delta`, `storage`, `alarm`. IDs are stable, never
renumbered; gaps leave room. Open questions are `U-rt-<n>` under [Unknowns](#unknowns): settle each by a case
against the pinned container, never by guessing.

Compatibility cases for these IDs run in the harness ([compat/](../../compat/README.md#socketio-cases)) against the
pinned container and t1scout. Recorded so far: **rt-storage-010** (`/storage` subscribe to `entries`, v3 `POST`,
one `create` whose `doc` has no `_id`; also exercises rt-storage-003 and rt-storage-014). It stays pending for
t1scout until t1scout serves API v2 subjects, API v3 and socket.io.

Examples use generated data only: token `phone-0123456789abcdef`, device `synthetic-cgm`, ids `65a4f0…`.

## Who uses what

| Client | socket.io use | Source |
|---|---|---|
| AAPS | `/storage` (`subscribe`, `create`/`update`/`delete`) always when "use websockets" is on; `/alarm` (`subscribe`, `announcement`/`alarm`/`urgent_alarm`/`clear_alarm`, `ack`) only if alarm or announcement notifications are enabled. Library `io.socket:socket.io-client` 2.1.2. **While the storage socket is up AAPS does no REST polling**; a (re)connect triggers one catch-up round. | AAPS: `SocketNsConnection.kt:143-178`, `:42-47`; `NsConnectHandler.kt:53-89`; `NSClientV3Plugin.kt:1205-1207`; `gradle/libs.versions.toml:199` |
| Nightscout web page | `/` (`authorize`, `dataUpdate`, `loadRetro`/`retroUpdate`) and `/alarm` (`subscribe`, every alarm event, `ack`), polling transport only | `client:1061-1064`, `:1092-1123`, `:1151-1158`, `:832` |
| LoopFollow | `/` (`authorize` `{client, history, secret: <access token>}`, then `connected` and `dataUpdate`); handshake query `token`. On by default. `dataUpdate` only decides which REST reads run now; while the socket is authorized LoopFollow polls less often. Library `socket.io-client-swift` 16.1.1. | [loopfollow.md](clients/loopfollow.md#socketio-lf18) |
| xDrip+, Juggluco, Loop, Trio, Nightguard | none | client survey README, "Realtime" section |

So for drop-in compatibility the **must-have** surface is `/storage` and `/alarm` (AAPS). The legacy `/` namespace
matters to the Nightscout web page and to LoopFollow, which treats it as optional (it polls at its normal rate
without it); t1scout's own UI does not need to speak it.

## Transport and protocol

| ID | Behaviour | Source |
|---|---|---|
| rt-proto-001 | Server library socket.io **4.8.3** (engine.io 6.6.10, socket.io-parser 4.2.7): Engine.IO protocol **v4**, Socket.IO protocol **v5**. | `package.json:151`, `package-lock.json:9889-9890,4786-4787,9928-9929` |
| rt-proto-002 | `allowEIO3: true`: Engine.IO v3 clients (socket.io 2.x) are accepted too. AAPS (Java client 2.1.2) speaks EIO v4, so EIO3 is needed only for old clients. | `ws:95-100` |
| rt-proto-003 | Transports `polling` and `websocket`; per-message deflate and HTTP compression above 512 bytes. No `path` option: the endpoint is the library default `/socket.io/`. | `ws:104-110` |
| rt-proto-004 | One server, three namespaces: `/` (legacy), `/storage`, `/alarm`. `/storage` and `/alarm` are attached only when API v3 is set up. | `ws:94-97,910-916`, `lib/api3/index.js:112-113`, `storageSocket:19,30`, `alarmSocket:21,79` |
| rt-proto-005 | AAPS builds the socket URL as the configured base URL (lower-cased, trailing `/` removed) + `/storage` or `/alarm`, i.e. a namespace, not a path; so it reaches `/socket.io/` at the host root. | AAPS: `SocketNsConnection.kt:144,163`; survey `aaps.md` "Configuration and base URL" |
| rt-proto-006 | The web page's own socket.io client script is served at `/socket.io/socket.io.js` (library feature). | `views/index.html:757` |

t1scout serves Engine.IO v4 and Socket.IO v5 at `/socket.io/` on the same port as the HTTP API. Namespaces `/storage` and `/alarm` are not attached yet. The legacy `/` namespace is not attached. Engine.IO v3 is refused at handshake (KD-85). Per-message deflate and HTTP compression of polling responses are not offered (KD-86). `/socket.io/socket.io.js` is not served (KD-88). Ping interval, ping timeout and max payload are set to 25 s, 20 s and 1 000 000 bytes; U-rt-5 still has to be confirmed against the pinned Nightscout container.

## Known differences (t1scout)

Nightscout behaviour stays in the tables above. t1scout differs as follows.

- **KD-85** Engine.IO v3 clients are refused at handshake. Nightscout sets `allowEIO3: true` (rt-proto-002).
- **KD-86** Polling responses are not HTTP-compressed and WebSocket messages are not per-message deflated. Nightscout compresses polling bodies above 512 bytes and offers per-message deflate (rt-proto-003). Clients fall back to no compression.
- **KD-87** A handshake credential that does not resolve fails namespace CONNECT with `connect_error` `Unauthorized`. Nightscout ignores handshake credentials. See [auth.md](auth.md#socketio).
- **KD-88** `/socket.io/socket.io.js` is not served (rt-proto-006).

## Legacy namespace `/`

Used by the Nightscout web page; not used by any surveyed client. Auth details: auth-ws-001…005.

| ID | Behaviour | Source |
|---|---|---|
| rt-legacy-001 | On every connect and disconnect the server emits `clients` with the current number of `/` connections to **all** `/` sockets (authorized or not). | `ws:162-172` |
| rt-legacy-002 | Client → `authorize` `{client, secret, token, history, status}` with ack. Only `secret`, `token`, `status` are read. On a credential error the socket is disconnected, no ack (auth-ws-003). | `ws:860-870`, `:126-147` |
| rt-legacy-003 | On success: emit `connected` (no payload); if `read`, join room `DataReceivers` and emit one **full** `dataUpdate` (rt-delta-001), with `status` added when the message had `status` truthy; then ack `{read, write, write_treatment}` (booleans). | `ws:872-888` |
| rt-legacy-004 | Without `read` the socket stays connected, gets the ack (with `read:false`) and no data. | `ws:875,888` |
| rt-legacy-010 | Client → `loadRetro` `{loadedMills}` with ack. Read access is the socket's `authorize` result, else the default roles. Denied → ack `{"result":"Not permitted"}`. Allowed → ack `{"result":"success"}`, then `retroUpdate` `{devicestatus: [...]}` with the whole in-memory devicestatus list (`opts` is ignored). | `ws:333-356` |
| rt-legacy-020 | Client → `dbAdd` / `dbUpdate` / `dbUpdateUnset` / `dbRemove` `{collection, _id?, data?}` with ack: legacy writes into `treatments entries devicestatus profile food activity`. Validation acks: `Invalid request`, `Wrong collection`, `Not authorized`, `Not permitted`, `Invalid data`, `Missing or invalid _id` (as `{"result":…}`). | `ws:45-52,262-320` |
| rt-legacy-021 | `dbUpdate`/`dbUpdateUnset`/`dbRemove` ack `{"result":"success"}` or `{"result":"Unable to process update"}` / `"Unable to process removal"`. `dbAdd` acks an **array** of stored (or matched) documents, `[]` on error. Dedup: treatments by `NSCLIENT_ID`, else fallback key, else "similar" within ±2 s; devicestatus by `NSCLIENT_ID` or `created_at`; profile by `NSCLIENT_ID` or `startDate` (replace). | `ws:367-428,439-495,507-567,594-807,815-851` |
| rt-legacy-022 | None of these writes emits a `/storage` event; they trigger a data reload (`data-received`), hence a `dataUpdate` delta. | `ws:425,492,655,677,721,755,776,798,848` |

The legacy write events (rt-legacy-020…022) were used by the removed AAPS v1 NSClient; no surveyed client sends
them. They are listed so a case can confirm t1scout refuses them cleanly if it chooses not to implement them.

## `dataUpdate`: full vs delta

The server keeps an in-memory window of recent data (`ddata`) and reloads it after writes and on a timer. After
each reload it diffs the new window against the previous one and pushes only the changes.

| ID | Behaviour | Source |
|---|---|---|
| rt-delta-001 | **Full** update (only on `authorize`): `{devicestatus, sgvs, cals, profiles, mbgs, food, treatments, dbstats}` (+`status`). No `delta` and no `lastUpdated` key. `devicestatus` holds, per device and per type key (`uploader pump openaps loop xdripjs`), the 10 newest records, merged and sorted by `mills`. Profile `store` keys containing `@@@@@` are dropped from the first profile. | `ddata:7,125-196`, `ws:878-885` |
| rt-delta-002 | Reload triggers: every `data-received` (any write, v1/v3/socket) and every heartbeat tick (`heartbeat` setting, default 60 s), debounced 1 s with leading and trailing call, max wait 5 s. After a reload, `data-processed` runs the diff. | `boot:3-4,360-381`, `lib/settings.js:37`, `lib/bus.js:7,35`, `ws:120-122` |
| rt-delta-003 | The diff runs only once a previous snapshot exists; the first reload after start only stores the snapshot. | `ws:894-905` |
| rt-delta-004 | **Delta** update `{delta: true, lastUpdated, …changed keys}` is emitted to `DataReceivers` only if something changed; otherwise nothing is sent. | `delta:8,155-166`, `ws:897-902,149-158` |
| rt-delta-005 | `sgvs`, `mbgs`, `cals`, `devicestatus`: only **added** records, keyed by `mills` + glucose value (`sgv`/`mgdl`); sorted by `mills` ascending. Removals and edits of these are **not** sent. | `delta:75-102,104-131` |
| rt-delta-006 | `treatments`: added records as-is; changed records (deep-equal by `_id`, ignoring `mgdl`) with `action: "update"`; vanished records as `{_id, mills, action: "remove"}`. Sorted by `mills`. | `delta:14-73,122` |
| rt-delta-007 | `profiles`: the whole array when it is not deep-equal to the previous one. `food`, `activity`, `dbstats` are **never** in a delta. | `delta:135-153`, `:106` |
| rt-delta-008 | `status` (a copy of the `/api/v1/status` object, built in the socket module) is added to a delta when the active profile switch changed since the last emit. | `ws:63-92,152-156` |
| rt-delta-010 | In-memory record shapes: `sgvs` `{_id, mgdl, mills, device, direction, filtered, unfiltered, noise, rssi, type:"sgv"}`, `mbgs` `{_id, mgdl, mills, device, type:"mbg"}`, `cals` `{_id, mills, scale, intercept, slope, type:"cal"}`. `mgdl` is always **mg/dL** (display units are applied by the receiver). `device` is replaced by `obscureDeviceProvenance` when set. `_id` is a string. | `loader:204-238`, `ddata:29-37` |
| rt-delta-011 | Window: entries 2 days on first load, then 15-minute increments merged into the cache; treatments 2.5 days; devicestatus 1 day (2 when the extended setting `devicestatus.days` is 2); food all. | `loader:158-159,297,458`, `:445-452` |

Example (generated): a delta after one new reading and one deleted treatment.

```json
{"delta":true,"lastUpdated":1768464005000,
 "sgvs":[{"_id":"65a4f0000000000000000001","mgdl":123,"mills":1768464000000,"device":"synthetic-cgm",
          "direction":"Flat","type":"sgv"}],
 "treatments":[{"_id":"65a4f0000000000000000002","mills":1768460400000,"action":"remove"}]}
```

## `/storage` namespace (API v3 change feed)

Auth details: auth-ws-010, auth-ws-011.

| ID | Behaviour | Source |
|---|---|---|
| rt-storage-001 | Client → `subscribe` `{accessToken, collections?}` with ack. Without a truthy `accessToken` → ack `{"success":false,"message":"Missing or bad accessToken"}`; same when the token does not resolve. The socket is **not** disconnected and may retry. | `storageSocket:57-80`, `lib/api3/const.json:45` |
| rt-storage-002 | `collections` must be an array; otherwise every enabled collection is requested. Enabled: `devicestatus entries food profile settings treatments`. Unknown names (AAPS sends `foods`) are silently skipped. | `storageSocket:92-97`, `lib/api3/index.js:67` |
| rt-storage-003 | Each requested collection the subject may read (`api:<col>:read`; `settings`: `api:settings:admin`) becomes a joined room. Ack `{"success":true,"collections":[…]}` in request order, or `{"success":false,"message":"Unauthorized to receive any collection"}` if none. | `storageSocket:96-113`, `lib/api3/const.json:46` |
| rt-storage-004 | A second `subscribe` adds rooms; rooms are never left. | `storageSocket:101` (join only, no leave) |
| rt-storage-010 | `create` `{colName, doc}` after a v3 `POST` that inserted. `doc` is the stored document **without `_id`**: client fields after v3 normalisation, `identifier`, `srvModified`, `srvCreated` (equal), `subject` when the token has a subject name. | `generic/create/insert.js:27-35,50`, `lib/api3/storage/mongoCollection/modify.js:15-19`, `lib/api3/storage/mongoCachedCollection/index.js:27-37` |
| rt-storage-011 | `update` `{colName, doc}` after a v3 `PUT` or a deduplicating `POST` (whole new document, new `srvModified`, `srvCreated` kept, `subject`). | `generic/update/replace.js:31-37,62` |
| rt-storage-012 | `update` `{colName, doc}` after a v3 `PATCH`: `doc` = stored document merged with the patch, new `srvModified`, `modifiedBy` when the subject has a name. | `generic/patch/operation.js:79-84,96-97` |
| rt-storage-013 | `delete` `{colName, identifier}` after a v3 `DELETE`, soft or `?permanent=true`; `identifier` is the path value as sent. No `doc`, no `srvModified`. Not emitted on 404. | `generic/delete/operation.js:65-70,92-96` |
| rt-storage-014 | Events are emitted after the HTTP response is sent, to the room named `colName`, so only sockets subscribed to that collection receive them. | `insert.js:48-50`, `storageSocket:121-144` |
| rt-storage-020 | **Only API v3 writes emit storage events.** v1 REST writes, legacy socket writes, v1/v3 bulk deletes and auto-prune do not. A reading uploaded by xDrip+ through `/api/v1/entries` therefore never reaches a connected AAPS by push. | search for `storage-socket-` in `lib/`: only `generic/create/insert.js:50`, `generic/update/replace.js:62`, `generic/patch/operation.js:97`, `generic/delete/operation.js:70,96` |

What AAPS reads: `colName`, `doc` (`identifier`, **required numeric `srvModified`**, else the frame is dropped,
then the collection's own fields) for `create`/`update`; `colName` + `identifier` for `delete`; handled
collections `devicestatus entries profile treatments settings` (and `foods`, which never arrives). A delete is
applied only for `treatments` and `entries`. (AAPS: `NsFrameHandler.kt:88-147,202-223`, `NsWsPayload.kt:52-56`.)

Examples (generated):

```json
// client → server, with ack
["subscribe",{"accessToken":"phone-0123456789abcdef",
              "collections":["devicestatus","entries","profile","treatments","foods","settings"]}]
// ack (token without api:settings:admin)
{"success":true,"collections":["devicestatus","entries","profile","treatments"]}
```

```json
// server → client (field set illustrative, see U-rt-1; v3 normalisation per v3-common-060…063)
["create",{"colName":"entries","doc":{"type":"sgv","sgv":123,"direction":"Flat","device":"synthetic-cgm",
  "app":"synthetic-uploader","date":1768464000000,"utcOffset":0,"created_at":"2026-01-15T08:00:00.000Z",
  "identifier":"5f8b2a7c-0000-4000-8000-000000000001","srvModified":1768464001000,
  "srvCreated":1768464001000,"subject":"phone"}}]
["delete",{"colName":"treatments","identifier":"5f8b2a7c-0000-4000-8000-000000000002"}]
```

## `/alarm` namespace

Auth details: auth-ws-020…022.

| ID | Behaviour | Source |
|---|---|---|
| rt-alarm-001 | On connect the socket joins room `AlarmReceivers` if the **default roles** grant `api:*:read`, before any `subscribe`. | `alarmSocket:25,41-51,126-129` |
| rt-alarm-002 | Client → `subscribe` with ack. `{accessToken}` → resolved as an access token; else `{secret, jwtToken}` (or no credential) → resolved like REST. Failure → ack `{"success":false,"message":"Missing or bad accessToken"}`. With `AUTHENTICATION_PROMPT_ON_LOAD` and neither `jwtToken` nor `secret` → the same failure ack. | `alarmSocket:148-160,201-230,268-271` |
| rt-alarm-003 | Success re-evaluates room membership with the resolved roles (join or **leave** `AlarmReceivers`). Ack: access-token path `{"success":true,"message":"Subscribed for alarms"}`; web path adds `read` and `ack` booleans. `success` is true even when the subject may not read (then no alarms arrive). | `alarmSocket:162,177-181,232-235,259-263` |
| rt-alarm-004 | Each successful `subscribe` registers an `ack` listener (repeated subscribes add more). | `alarmSocket:168,239` |
| rt-alarm-010 | Server → `AlarmReceivers`, one event per notification, chosen in this order: `clear: true` → `clear_alarm`; level 1 (WARN) → `alarm`; level 2 (URGENT) → `urgent_alarm`; `isAnnouncement` → `announcement`; anything else → `notification`. An announcement at WARN/URGENT level is therefore sent as `alarm`/`urgent_alarm`. | `alarmSocket:280-297`, `lib/constants.json:19-24` |
| rt-alarm-011 | Alarm payload is the notification object: `level` (number −3…2), `title`, `message`, `group` (default `"default"`; announcements `"Announcement"`), `plugin` (the plugin object, serialised), optional `eventName`, `pushoverSound`, `debug`, `isAnnouncement`. | `notif:104-113`, `lib/plugins/simplealarms.js:24-34`, `lib/plugins/treatmentnotify.js:93-100` |
| rt-alarm-012 | Clear payload: `{clear:true, title:"All Clear", message, group}` with `message` = `"<group> - <Urgent\|Warning…> was ack'd"` after an ack, or `"Auto ack'd alarm(s)"` when the condition ended. No `level`. | `notif:52-53,185-195`, `lib/levels.js:17-24` |
| rt-alarm-013 | Alarms are evaluated after every data reload (rt-delta-002): per group the highest of URGENT/WARN is sent unless snoozed, and is **re-sent on each reload** until acked. INFO-and-below notifications and announcements are sent on each reload while their condition holds. | `boot:372-378`, `notif:58-67,125-159` |
| rt-alarm-020 | Client → `ack` with positional arguments `(level, group, silenceTime)`. Honoured only with `notifications:*:ack`. Silences that level and group for `silenceTime` ms (default 30 min); acking level 2 also acks level 1; an ack inside an active silence is ignored. Then `clear_alarm` goes to all receivers. | `alarmSocket:164-175,239-251`, `notif:3,161-198` |

AAPS reads `message`, `level`, `title`, `group` and acks with `(level, group, silenceForMillis)` (AAPS:
`NsFrameHandler.kt:225-259`, `jvm: SocketIoNsSocket.kt:51-53`). AAPS ignores `notification`.

Examples (generated):

```json
["urgent_alarm",{"level":2,"title":"Urgent LOW","message":"BG Now: 52 mg/dl","eventName":"low",
  "group":"default","plugin":{"name":"simplealarms","label":"Simple Alarms","pluginType":"notification"}}]
["ack",2,"default",1800000]
["clear_alarm",{"clear":true,"title":"All Clear","message":"default - Urgent was ack'd","group":"default"}]
```

## Consequences for t1scout

1. Implement `/storage` and `/alarm` exactly (event names, ack shapes, message strings verbatim, `srvModified` in
   every `create`/`update` doc); AAPS depends on them and stops polling while connected.
2. Emit `create`/`update`/`delete` from **one place in the storage layer**, after the write commits. v1 writes
   also emit (backlog decision 7, #122), which closes the rt-storage-020 gap for xDrip+ → AAPS setups.
   The in-process feed fires at commit, before the later HTTP route writes the response. Nightscout emits
   `/storage` events after the HTTP response (rt-storage-014). A client can therefore receive a `/storage`
   echo before its own HTTP response (`_id` / `identifier`) and fail to match the echo to the pending upload.
   M4 chooses whether `/storage` waits until after the response.
   `srvModified` is not monotonic across feed batches: listeners advance a history cursor with
   `max(srvModified)` over the events they apply. A lower stamp is not a gap.
   If the request future is dropped after `WriteTx::commit` has spawned, COMMIT and the feed send still
   complete. Runtime shutdown drops spawned tasks; that is the crash case, and listeners resync from storage.
3. Accept EIO v4 / SIO v5; EIO v3 only if older clients must be served (rt-proto-002).
4. Glucose in pushes stays mg/dL on the wire; units are a display concern (rt-delta-010).
5. The legacy `/` namespace (`dataUpdate`, `retroUpdate`, `db*`) can wait until a client needs it; t1scout's UI
   can use `/storage` or its own channel.

## Unknowns

- U-rt-1: Exact field set of `create`/`update` docs per collection on the pinned container, in particular whether
  `PUT`/`PATCH` docs carry `_id` (rt-storage-011/012: the stored document comes from `findOne`, whose
  normalisation was not traced). Settled for an `entries` `create` by rt-storage-010: `doc` is the client fields,
  `identifier`, `created_at` (from `date`), `srvModified`, `srvCreated` and `subject`, no `_id`. Still open for other
  collections and for `update`.
- U-rt-2: Full serialised form of `plugin` in alarm payloads (only the plugin's own data fields are expected;
  functions are dropped by JSON) and whether `debug` holds anything sensitive beyond thresholds and last SGV.
- U-rt-3: Whether socket.io 4.8.3 still reads the legacy option keys `log level`, `browser client *`
  (`ws:96,101-103`); expected to be ignored.
- U-rt-4: Behaviour with a reverse-proxied sub-path (`/sub/socket.io/`); Nightscout sets no `path`, AAPS keeps
  the sub-path in the URL it gives the client library.
- U-rt-5: `pingInterval`/`pingTimeout`/`maxHttpBufferSize` are library defaults (not set by Nightscout); record
  their values from the pinned container's handshake (`0{"sid":…,"pingInterval":…}`).
- U-rt-6: Whether `delete` arrives for every stored form when a v1 record is deleted by v3 identifier (one event
  per request is emitted, rt-storage-013, but AAPS may know the record under another id).
