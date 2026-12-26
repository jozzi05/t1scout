# Client survey: xDrip+

How xDrip+ talks to Nightscout: what it sends, what it reads, how it authenticates and how it reacts to errors.
Summary and comparison with other clients: [README.md](README.md).

## Source

| | |
|---|---|
| Repository | `NightscoutFoundation/xDrip` (branch `master`) |
| Commit | `e02fd01c1f16fe819a522d83a65e203a1089a41e` (`e02fd01`, committed 2026-12-11) |
| Read on | 2026-12-12 |

Citations are `path:line` in that commit. All paths are under `app/src/main/java/com/eveningoutpost/dexdrip/`, and
these files are abbreviated:

| Short | File |
|---|---|
| `NU` | `utilitymodels/NightscoutUploader.java` |
| `NT` | `utilitymodels/NightscoutTreatments.java` |
| `NBD` | `utilitymodels/NightscoutBatteryDevice.java` |
| `NF` | `cgm/nsfollow/NightscoutFollow.java` |
| `NFS` | `cgm/nsfollow/NightscoutFollowService.java` |
| `NSC` | `cgm/nsfollow/NsServerCapabilities.java` |
| `NURL` | `cgm/nsfollow/utils/NightscoutUrl.java` |

xDrip+ has two independent Nightscout features with separate settings and code: the **uploader** (REST API
upload, optional treatment download) and the **Nightscout follower** (a data source that reads another person's
Nightscout). Both use **API v1 only**, with the `api-secret` header. No socket.io, API v2 or API v3 use was found.

Out of scope: the "MongoDB direct" uploader (`NU:1187-1386`) writes to the database, not to the API; xDrip+'s own
local web service (`webservices/`) is a server, not a client.

## Uploader

### Configuration and base URL

- Setting `cloud_storage_api_base` holds **one or more base URLs separated by spaces**; each is processed in turn
  (`NU:461-473`, `NU:482`). A trailing `/` is added if missing (`NU:468`).
- The secret is the **user-info part of the URL** (`https://<secret>@host/api/v1/`) (`NU:493`). The user-info is
  removed from the URL before requests are made (`NU:499`).
- The URL path decides the API version: a path ending in `/v1/` is "API v1" (`NU:491`). Without user-info and
  without `/v1/`, a **legacy mode** is used (`NU:494-495`, `NU:512`); with `/v1/` and no secret the upload throws
  "Starting with API v1, a pass phase is required" (`NU:496-497`).
- All request paths are relative to that base, so with the usual base `https://host/api/v1/` they resolve to
  `/api/v1/<path>` (Retrofit base URL, `NU:504-505`; paths `NU:130-162`).
- Hosts starting with `192.168.` are skipped when no LAN is connected (preference default on) (`NU:487-490`).
- A single-label host or one ending in `.local` is resolved by mDNS first (`NU:316-352`).

### Authentication

- `api-secret: <SHA-1 hex of the user-info>` on every v1 call (`NU:508`; header declared on each method,
  `NU:131-162`). The hash is lowercase hex (Guava `Hashing.sha1().hashBytes(...).toString()`).
- No code path sends an access token (`?token=`, `Authorization`) to Nightscout. A token typed into the URL
  user-info would be sent as its SHA-1, not as the token. See U-xdrip-1.
- Legacy mode (no `/v1/`) sends **no auth header** for entries and devicestatus (`NU:133-137`, `NU:546`, `NU:1177`).

### Endpoints

Paths assume the base `https://host/api/v1/`.

| # | Method | Path | Query | Body | Response used | When | Source |
|---|---|---|---|---|---|---|---|
| X1 | GET | `/api/v1/status.json` | none | none | `version` only (stored, used to refuse download on `0.6`/`0.7`/`0.8`) | during upload/download rounds, rate-limited: at most every 20 s while nothing is stored, every 24 h once stored, every 1 h after an error | `NU:142-143`, `NU:216-243`, `NU:201-213` |
| X2 | POST | `/api/v1/entries` | none | JSON **array** of `sgv`, `mbg` and `cal` entries | status code only | each upload round with new readings | `NU:130-131`, `NU:557-580` |
| X3 | POST | `/api/v1/devicestatus` | none | **one JSON object** (not an array) per battery | status code only | after X2 succeeds, once per battery whose level changed (some battery types always) | `NU:136-140`, `NU:582`, `NU:1119-1184` |
| X4 | PUT | `/api/v1/treatments` | none | **one treatment object** per request, with `_id` | status code only | each queued treatment insert or update | `NU:148-149`, `NU:880-910` |
| X5 | GET | `/api/v1/treatments.json` | `find[uuid]=<uuid>` | none | `[0]._id` | before deleting a treatment whose reference is not a 24-char id | `NU:155-156`, `NU:810-834` |
| X6 | DELETE | `/api/v1/treatments/{_id}` | none | none | status code only | queued treatment delete | `NU:158-159`, `NU:836-847` |
| X7 | GET | `/api/v1/treatments` | none (no suffix, no `count`, no `find`) | none | full JSON array, plus `Last-Modified` and `Etag` headers | only if "download treatments" is enabled: after each upload round, and at most once per 60 s via `launchDownloadRest` | `NU:151-153`, `NU:191-199`, `NU:290-297`, `NU:406-444` |
| X8 | POST | `/api/v1/activity` | none | JSON array of heart-rate, step or motion records | status code only | only with `use_pebble_health` **and** engineering mode | `NU:161-162`, `NU:605-615`, `NU:923-1066` |
| X9 | POST | `/api/v1/treatments` | none | JSON array | status code only | **unreachable today**: the insert array is never filled (`NU:804-806`), all writes go through X4 | `NU:145-146`, `NU:859-878` |
| X10 | POST | `<base>/entries`, `<base>/devicestatus` | none | one entry object per request; devicestatus object | status code only | legacy mode only (base without `/v1/`) | `NU:544-555`, `NU:698-708` |

Notes on specific calls:

- **X7 sends no usable conditional header.** The `If-Modified-Since` header is deliberately renamed to
  `BROKEN-If-Modified-Since` (`NU:151-153`), so the server never sees it. The code still handles a `304`
  (`NU:418-421`) and stores `Last-Modified` (`NU:425`) and `Etag`; a response whose `Etag` equals the previous one
  is skipped (`NU:426-434`). With no suffix and no `Accept`, X7 relies on `/api/v1/treatments` answering JSON
  (v1 spec `v1-treatments` endpoint table: all suffixes answer JSON), and gets the default 100 newest treatments
  of the last 4 days (`v1-treatments-001`, `v1-treatments-003`).
- **X4 is an upsert by `_id`.** Before sending, `_id` is set to `uuid_to_id(uuid)` (`NU:884`): a UUID with dashes
  removed and cut to 24 chars, or the first 24 hex chars of its MD5 for non-standard ids (`NU:245-256`). Each
  request carries one object (`NU:881-888`).
- **X5/X6:** if the queued reference is already 24 chars it is used directly; otherwise it is looked up with
  `find[uuid]` and the first result's `_id` is taken (`NU:813-834`). No usable id → the delete is dropped, not
  retried (`NU:844-846`).
- X3 is built as an array but the single object is what is sent (`NU:1149-1160`, `NU:1172`).

### Fields written

| Call | Fields | Source |
|---|---|---|
| X2 `sgv` | `device` (`xDrip-<collection method>`, optional source info), `date` (ms), `dateString` (`yyyy-MM-dd'T'HH:mm:ss.SSSZ`, device time zone, e.g. `+0100`), `sgv` (int mg/dL), `delta` (3 decimals), `direction`, `type: "sgv"`, `filtered`, `unfiltered` (×1000), `rssi: 100`, `noise`, `sysTime` (same format as `dateString`) | `NU:651-696` |
| X2 `mbg` | `device`, `type: "mbg"`, `date`, `dateString`, `mbg` (mg/dL), `sysTime` | `NU:710-742` |
| X2 `cal` | `device`, `type: "cal"`, `date`, `dateString`, `slope`, `intercept`, `scale`, `sysTime`; skipped when slope is 0 | `NU:745-771` |
| X3 | `device` (battery device name, e.g. phone or transmitter), `uploader` object: at least `battery` (integer percent) and `type`; transmitter variants add `days`, `daysEstimate`, `status`, `voltagea`, `voltageb`, `resistance`, `temperature`, `lastQueried` and a **string** `battery` | `NU:1157-1158`, `NBD:103-134`, `NBD:171-175` |
| X4 | `timestamp` (ms), `eventType`, `enteredBy`, `notes`, `uuid`, `carbs`, `insulin`, optional `insulinInjections` (JSON string), `created_at` (as stored by xDrip+), `sysTime`, `_id` | `NU:773-793`, `NU:884` |
| X8 | `type` (`hr-bpm`, `steps-total`, `motion-class`), `timeStamp` (ms), `created_at` (ISO), plus `bpm`/`accuracy`, `steps` or `class` | `NU:934-943`, `NU:983-990`, `NU:1034-1041` |

Treatments whose `enteredBy` ends with `via Nightscout` or contains `Nightscout Loader` are not sent back
(`NU:776-777`).

### Fields read (treatment download, X7)

`NT:31-170` parses the response as a JSON array and reads `_id` (required: a record without `_id` throws and aborts
processing of the rest of the response, `NT:40-41`), `uuid`, `eventType`, `enteredBy`, `glucoseType` (`"Finger"` → blood test), `glucose`, `units`
(`"mmol"` → converted), `created_at` (ISO, parsed tolerantly), `carbs`, `insulin`, `insulinInjections`, `notes`
(`NT:38-129`). Records with neither carbs, insulin nor notes are ignored (`NT:128`).

### Scheduling

- Uploads are queue driven: new readings, calibrations, blood tests and treatments are queued and a sync task
  uploads pending items (`utilitymodels/UploaderTask.java:58`, `:171-173`; `services/SyncService.java:41`). There is
  no fixed timer in the uploader; in practice one round per new CGM reading (typically every 5 min).
- All requests: connect timeout 30 s, read/write timeout 60 s (`NU:97-98`, `NU:178-181`).

### Request encoding

- Request bodies are **gzip-compressed** (`Content-Encoding: gzip`) once a host is believed to support it
  (`NU:185`, `NU:1409-1410`, `utils/framework/GzipRequestInterceptor.java:38-45`). A host is marked as supporting
  gzip when a response has an `Accept-Encoding` header containing `gzip`, or an `X-Powered-By` header containing
  `Express` or `ASP.NET` (`NU:1069-1104`). The mark is never cleared (`NU:1091`).

### Error handling

- Any non-2xx on X2 throws; the whole round for that base URL fails, queue items stay pending and are retried in a
  later round (`NU:579`, `NU:518-522`, `utilitymodels/UploaderTask.java:183-190`).
- X3 failures are logged and ignored (`NU:581-585`).
- X4/X5/X6 failures throw inside the treatment step, which is caught and logged; if the error message is exactly
  `Not Found`, xDrip+ tells the user to enable the careportal plugin (`NU:588-602`). This matches Nightscout
  removing treatment write routes when `careportal` is disabled.
- Repeated failures: logged after ~6 h of failures, user notification after ~24 h if enabled (`NU:118-121`,
  `NU:619-649`).

## Nightscout follower

### Configuration and auth

- Setting `nsfollow_url` (`NF:147-149`) is used as the HTTP base URL and parsed for the secret (`NURL:34-45`
  appends `/api/v1/` for that parsing only).
- The secret is the URL user-info; it is sent as `api-secret: <SHA-1 hex>` (`NURL:70-86`, `NF:52-62`). Without
  user-info the header is omitted (Retrofit drops a null header value), i.e. anonymous read.
- Requests use **absolute paths** (`/api/v1/...`), so any sub-path in the follow URL is ignored (`NF:52-61`).
- Every follower request sends `User-Agent: xDrip+ <version>` (`NF:48-50`).

### Endpoints

| # | Method | Path | Query | Response fields read | When | Source |
|---|---|---|---|---|---|---|
| F1 | GET | `/api/v1/entries.json` | `count=10`, `rr=<now ms>` (cache-buster) | see below | first poll, when no local reading exists | `NF:52-53`, `NF:115-118` |
| F2 | GET | `/api/v1/entries.json` | `count=2880`, `find[date][$gt]=<ms>` (sent **unencoded**: `$` literal), `rr=<now ms>` | see below | every poll once a local reading exists; `<ms>` = newer of last local reading and now − 24 h | `NF:55-56`, `NF:108-114` |
| F3 | GET | `/api/v1/treatments` | none (no suffix) | same as X7 (`NT:31-170`) | only if treatment download enabled; at most once per 60 s | `NF:58-59`, `NF:123-132` |
| F4 | GET | `/api/v1/devicestatus.json` | `count=1` | `uploaderBattery`, `uploader.battery`, `isCharging`, `pump.battery.percent`, `pump.reservoir`, `date` | at most every 5 min | `NF:61-62`, `NF:133-141`, `NF:166-187`, `cgm/nsfollow/messages/DeviceStatus.java:16-50` |

Entry fields read by F1/F2: `_id`, `date`, `dateString`, `delta`, `device`, `direction`, `filtered`, `noise`, `rssi`,
`sgv`, `sysTime`, `type`, `unfiltered` (`cgm/nsfollow/messages/Entry.java:14-39`). The timestamp is `date` when it
is > 1 000 000, else `sysTime`, else `dateString` (`Entry.java:41-62`). Only `sgv`, `filtered`, `unfiltered`,
`noise` and the timestamp are stored; a reading within 10 s of an existing one is skipped
(`cgm/nsfollow/EntryProcessor.java:36-56`). `type` is not checked: an `mbg` or `cal` entry would be read as a
reading with `sgv` 0 (see U-xdrip-4).

### Polling

- The next poll is scheduled from the last reading's time plus the sensor sample period (5 min by default),
  plus a grace of 10 s and an optional user lag (`NFS:97-99`, `NFS:190-200`).

### Error handling

- F4: any 4xx marks devicestatus unsupported for that URL for 6 h; a later success clears it (`NF:189-217`,
  `NSC:31`, `NSC:48-78`). The comment names Juggluco's local server as the reason (it answers 400).
- F1–F3: non-success responses are shown as a status message; nothing is retried before the next scheduled poll
  (`cgm/nsfollow/NightscoutCallback.java:34-48`, `NF:85-104`).

## What t1scout must provide for xDrip+

- v1 `entries` POST (array, mixed `sgv`/`mbg`/`cal`), `devicestatus` POST (single object), `treatments` PUT
  (single object upsert by `_id`), `treatments` DELETE by `_id`, `treatments.json?find[uuid]=…`, `status.json`.
- v1 reads: `entries.json` with `count`, `find[date][$gt]` (numeric ms, literal `$`), and an unknown extra
  parameter (`rr`) that must be ignored; `treatments` **without suffix answering JSON**; `devicestatus.json?count=1`.
- `api-secret` header with SHA-1 hex; anonymous reads for the follower when no secret is set.
- Gzip request bodies (`Content-Encoding: gzip`) on all xDrip+ POST/PUT calls once xDrip+ has seen `X-Powered-By:
  Express` (Nightscout sends it). t1scout must either accept gzip bodies or never trigger detection; see U-xdrip-2.
- `POST /api/v1/activity` only matters for engineering-mode users; see [v1/activity.md](../v1/activity.md) (X8, v1-activity-020).

## Unknowns

| ID | Question | Why it matters |
|---|---|---|
| U-xdrip-1 | Does any xDrip+ setup send an access token instead of the API secret? Not found in the uploader or follower code; only SHA-1 of the URL user-info is sent. | Decides whether t1scout must accept SHA-1-of-token in `api-secret`. xDrip+ itself doesn't seem to need it, but pinned Nightscout accepts it (`lib/authorization/index.js:201-205`) and Loop and Trio users rely on it (#12), so t1scout should accept it. |
| U-xdrip-2 | Does pinned Nightscout accept `Content-Encoding: gzip` request bodies on v1 writes (body-parser inflates by default, but limits and errors are untested)? | If yes, t1scout must inflate gzip bodies; xDrip+ enables gzip once it sees `X-Powered-By: Express`. |
| U-xdrip-3 | Which `dateString`/`sysTime` forms does Nightscout store when given `+0100`-style offsets without a colon? | Affects `find[dateString]` queries by other clients. |
| U-xdrip-4 | Do follower users ever receive non-`sgv` entries in F1/F2 (query has no `find[type]`)? | xDrip+ would store them as 0 mg/dL readings; t1scout should return exactly what Nightscout returns. |
| U-xdrip-5 | Is the legacy mode (base URL without `/v1/`, no secret) still used by anyone? | Probably not; t1scout can skip it unless a case shows otherwise. |
