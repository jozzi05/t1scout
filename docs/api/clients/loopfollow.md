# Client survey: LoopFollow

How LoopFollow talks to Nightscout: what it reads, how it signs in, how it reacts to errors and how often it asks.
Summary and comparison with other clients: [README.md](README.md).

## Source

| | |
|---|---|
| Repository | `loopandlearn/LoopFollow` (branch `main`, the default) |
| Commit | `d17ae392983cfc47f0fdd811d5f38dbd61ed693d` (`d17ae39`, tag `v9.1.0`, committed 2026-12-28) |
| Read on | 2027-01-02 |

Citations are `path:line` in that commit, with these abbreviations:

| Short | Path |
|---|---|
| `NU` | `LoopFollow/Helpers/NightscoutUtils.swift` (URL building, status check, token creation) |
| `NSVM` | `LoopFollow/Nightscout/NightscoutSettingsViewModel.swift` (the Nightscout settings screen) |
| `CN/` | `LoopFollow/Controllers/Nightscout/` (one file per data read) |
| `SOCK` | `LoopFollow/Controllers/Nightscout/NightscoutSocketManager.swift` (socket.io) |
| `DSS` | `RemoteShared/DeviceStatusSummary.swift` (device status query, shared by phone and watch) |
| `SF` | `LoopFollowWatch/StandaloneFetcher.swift` (watch reads while the phone is away) |
| `T/` | `LoopFollow/Task/` (polling schedule) |

LoopFollow is a **follower** for caregivers of people using Loop, Trio or OpenAPS-style systems: glucose, loop status,
treatments, basal profile, alarms, a watch app and Live Activities. Against Nightscout it **only reads**. It uses
**API v1** reads with `?token=`, **API v2** subjects (only to create a token from the API secret),
**`/api/v2/properties/dbsize`**, and the **legacy socket.io `/` namespace** (on by default). No API v3 use was found
(a search for `api/v3` over the Swift sources finds nothing).

Out of scope:

- **Remote commands** (boluses, carbs, overrides, temp targets) go to the looping phone as Apple push notifications,
  sent by LoopFollow itself to Apple's push service (`RemoteShared/APNSDelivery.swift:42-55`). Nightscout only
  supplies the phone's push details, read from the profile (LF9: `deviceToken`, `bundleIdentifier`, `teamID`,
  `isAPNSProduction`; `CN/NSProfile.swift:47-53`).
- `POST` helpers for `/api/v2/notifications/loop` exist (`NU:46-61`, `NU:392-454`) but nothing calls them (a search for
  `executePostRequest` and `temporaryOverride` finds only these definitions). LoopFollow never writes to Nightscout.
- **LF Hub mode**: a separate LoopFollow service follows Nightscout and the app reads the hub instead
  (`NU:137-168`, `SOCK:38-42`). The hub's own requests are not in this repository (U-loopfollow-5).
- Dexcom Share, telemetry and Live Activity pushes go to other services (`Pods/ShareClient/`,
  `LoopFollow/Helpers/Telemetry.swift`, `LoopFollow/LiveActivity/APNSClient.swift`).

## Configuration and base URL

- Settings: Nightscout URL and an optional **access token** (`Storage.shared.url`, `Storage.shared.token`). "Nightscout
  on" means only that the URL is not empty (`LoopFollow/ViewControllers/MainViewController.swift:13-15`).
- A pasted URL with `?token=` is split into URL and token **only when the token matches `^[^-\s]+-[0-9a-fA-F]{16}$`**,
  a name without `-` followed by exactly 16 hex characters (`NSVM:155-178`). Otherwise the URL is lower-cased, every
  character outside `A-Za-z0-9:/._-` is removed (so `?` and `=` go) and trailing slashes are dropped (`NSVM:180-186`).
- **Data reads drop any sub-path**: the path of the configured URL is replaced by the endpoint (`NU:198-200`,
  `SF:64-65`). The status check keeps it (string concatenation, `NU:170-171`) and so does token creation
  (`appendingPathComponent`, `NU:517`, `:533`, `:549`). A sub-path site therefore passes the status check, then
  every data read goes to the host root.
- Switches that change requests: "download treatments" (`LoopFollow/Task/TreatmentsTask.swift:17`), the number of
  days shown (`downloadDays`, default 1, `LoopFollow/Storage/Storage.swift:171`), "show yesterday's line" (one more
  day of readings, `CN/BGData.swift:10-13`) and "Enable WebSocket" (default on, `LoopFollow/Storage/Storage.swift:255`).

## Authentication

- Every v1 read and `/api/v2/properties/dbsize` sends **`?token=<access token>`**, and nothing when the token is empty
  (`NU:202-206`). No `api-secret` header and no `Authorization` header on reads.
- **The status check always adds `?token=`, even when the token is empty**: `createURLRequest` takes an optional
  token, and the stored token is a non-optional string, so it is never `nil` (`NU:173-176`, `NU:221-234`). A site
  without a token set gets `GET /api/v1/status.json?token=`.
- The socket sends the token twice: as the handshake query parameter `token` (`SOCK:118-120`) and as `secret` in the
  `authorize` message (`SOCK:181-195`). Pinned Nightscout reads `secret` as an API secret hash or an access token
  (auth-ws-001, [auth.md](../auth.md)), so a raw access token works there.
- The API secret is never stored. It is used only to create a token (below), sent as `api-secret: <SHA-1 hex>`
  (`NU:494`, `NU:607-611`).

### Creating a token from the API secret

When the status check answers 401 and the value in the token field does not look like a token, LoopFollow asks
whether it is the API secret: `GET /api/v2/authorization/subjects` with `api-secret` (LF2), **200** means yes
(`NSVM:355-362`, `NSVM:266-287`, `NU:509-530`). It then offers to create a read-only token (`NSVM:258-263`,
`NSVM:289-313`):

1. `GET /api/v2/authorization/subjects` (LF3). If a subject named `LoopFollow` is listed, its `accessToken` is used
   (`NU:496-500`, `NU:532-545`).
2. Otherwise `POST /api/v2/authorization/subjects` `{"name":"LoopFollow","roles":["readable"]}` (LF4), reading only
   `_id` from the answer, an array or a single object (`NU:548-577`).
3. **LoopFollow calculates the token itself** with Nightscout's formula (auth-token-003): the name lower-cased and cut
   to 10 word characters, `-`, then the first 16 hex of `sha1(sha1hex(secret) + _id)` (`NU:579-588`). The code
   comment says Nightscout's subject cache is not refreshed right after a write, so reading the token back is not
   reliable (`NU:482-486`).
4. It checks the token with the status check (LF1) up to 8 times, 0.5 s to 2 s apart. If all fail it shows a calm
   "pending" state, not an error (`NSVM:202-246`).

Answers: 2xx is success; **401 or 403** means a wrong secret; **404** means "site not found"; anything else is
"could not create a token" (`NU:590-605`, `NSVM:315-332`).

**t1scout does not accept calculated tokens.** t1scout's tokens are random and stored only as keyed hashes
([auth.md](../auth.md), "Access tokens derived from `API_SECRET`"), so step 3 gives a token no t1scout site knows, and
the "create a token" button cannot work. What the user does instead: create a read-only token in t1scout and paste
it into LoopFollow's token field (or paste the site URL with `?token=…`). The docs for this are part of issue #164
(v2 subjects). Two details matter for that paste (U-loopfollow-3):

- LoopFollow recognises a token only in the form `<name without ->-<exactly 16 hex>` (`NSVM:165-167`, `NSVM:250-256`).
  A longer hex part still works when typed into the token field, but a URL with such a token is mangled instead of
  split (see "Configuration and base URL"), and after a failed check LoopFollow probes it as an API secret.
- If t1scout serves v2 subjects, a second tap on "create" would find the subject `LoopFollow` from the first tap and
  use its `accessToken` from the list (step 1), which works where the list returns tokens ([auth.md](../auth.md), D3)
  and the `api-secret` header is switched on.

## Endpoints

Query keys are sent in no fixed order (a Swift dictionary, `NU:208-210`). Date formats: **`<ISO>`** = ISO 8601 UTC
with milliseconds and `Z` (`ISO8601DateFormatter` with fractional seconds, for example `DSS:95-98`); **`<ISO-s>`** =
`yyyy-MM-dd'T'HH:mm:ss` in UTC **without milliseconds and without `Z`** (`LoopFollow/Helpers/DateTime.swift:72-93`);
`<ms>` = epoch milliseconds.

| # | Method | Path | Query (besides `token`) | Success | When | Source |
|---|---|---|---|---|---|---|
| LF1 | GET | `/api/v1/status.json` | `token=` always, **empty when no token is set** | **200**, then reads `authorized` (optional) | settings edits; after a failed glucose read (at most every 5 min); hub setup | `NU:220-293`, `NSVM:190-200`, `LoopFollow/Banner/BannerManager.swift:93-117`, `:43`, `LoopFollow/Hub/HubSourceSync.swift:329` |
| LF2 | GET | `/api/v2/authorization/subjects` | none; `api-secret` header, `Accept: application/json` | exactly **200** = it is the secret | after a failed check, when the token field does not look like a token | `NU:509-530`, `NSVM:266-287` |
| LF3 | GET | `/api/v2/authorization/subjects` | as LF2 | 2xx, JSON array of subjects | "create token" | `NU:532-545` |
| LF4 | POST | `/api/v2/authorization/subjects` | body `{"name":"LoopFollow","roles":["readable"]}` | 2xx, `_id` in an array or object | "create token", when LF3 has no `LoopFollow` | `NU:548-577` |
| LF5 | GET | `/api/v1/entries.json` | `count=<days × 1152>`, `find[date][$gte]=<ms now − days>`, `find[type][$ne]=cal` | body decodes (status not checked) | glucose poll | `CN/BGData.swift:69-78`, `LoopFollow/Helpers/Globals.swift:26` |
| LF6 | GET | `/api/v1/devicestatus.json` | `find[created_at][$gte]=<ISO now − 24 h>`, `find[created_at][$lte]=<ISO now + 60 s>`, `find[$or][0][loop][$exists]=true`, `find[$or][1][openaps][$exists]=true`, `count=1` | body is a JSON array | loop status poll | `DSS:24-32`, `CN/DeviceStatus.swift:11-31` |
| LF6′ | GET | `/api/v1/devicestatus.json` | `count=1` only | as LF6 | when LF6 answers `[]` | `DSS:35`, `CN/DeviceStatus.swift:19-20` |
| LF7 | GET | `/api/v1/treatments.json` | `find[created_at][$gte]=<ISO-s now − days>`, `find[created_at][$lte]=<ISO-s now + 6 h>`, `count=<max(days × 100, 5000)>` | body is a JSON array | treatments poll, when "download treatments" is on | `CN/Treatments.swift:88-113` |
| LF8 | GET | `/api/v1/treatments.json` | `find[eventType]=Site Change` \| `Sensor Start` \| `Insulin Change`, `find[created_at][$gte]=<ISO-s now − 60 days>` (not for `Site Change`), `find[created_at][$lte]=<ISO-s now>`, `count=1` | body decodes | only when LF7 held no such event and none is known | `CN/CAge.swift:8-17`, `CN/SAge.swift:8-19`, `CN/IAge.swift:8-19`, `CN/Treatments/SiteChange.swift:7-14` |
| LF9 | GET | `/api/v1/profiles.json` | `count=1`, `find[startDate][$lte]=<ISO now + 60 s>` | body decodes | profile poll; statistics; opening a remote profile command | `CN/Profile.swift:9-15`, `LoopFollow/Stats/StatsDataFetcher.swift:98-104`, `LoopFollow/Remote/Profiles/ProfileCommandFlow.swift:61-65` |
| LF10 | GET | `/api/v1/profiles.json` | `count=1000` | body decodes | remote settings diagnostics | `LoopFollow/Remote/Settings/RemoteSettingsViewModel.swift:42`, `:236-250` |
| LF11 | GET | `/api/v2/properties/dbsize` | none | body decodes (optional) | every 6 h | `CN/DBSize.swift:30-40`, `NU:62-63`, `T/DBSizeTask.swift:9`, `:28` |
| LF12 | GET | `/api/v1/entries.json` | `count=<days × 1440>`, `find[date][$gte]=<ms>`, `find[date][$lte]=<ms>`, `find[type][$ne]=cal` | body decodes | statistics screen | `LoopFollow/Stats/StatsDataFetcher.swift:26-34` |
| LF13 | GET | `/api/v1/treatments.json` | `find[created_at][$gte]=<ISO>`, `find[created_at][$lte]=<ISO>`, `count=<max(days × 100, 5000)>` | body is a JSON array | statistics screen | `LoopFollow/Stats/StatsDataFetcher.swift:139-158` |
| LF14 | GET | `/api/v1/treatments.json` | `find[created_at][$gte]=<ISO end − 365 days>`, `find[created_at][$lt]=<ISO end>`, `count=100` | any answer, then JSON parse | treatment list, one page per scroll | `LoopFollow/Treatments/TreatmentsView.swift:1505-1545`, `:1410` |
| LF15 | GET | `/api/v1/devicestatus.json` | `find[created_at][$gte]=<ISO t − 30 min>`, `find[created_at][$lte]=<ISO t + 30 min>`, `count=30` | body is a JSON array | opening one treatment | `LoopFollow/Treatments/TreatmentsView.swift:825-838` |
| LF16 | GET | `/api/v1/devicestatus.json` | `count=100`, `find[created_at][$gte]=<ISO>`, then `find[created_at][$lte]=<ISO>` or, for later pages, `find[created_at][$lt]=<ISO oldest so far>` | body is a JSON array | loop history charts, several pages | `CN/DeviceStatusHistory.swift:39`, `:236-253`, `:293`, `LoopFollow/Controllers/Nightscout/DeviceStatusHistorySample.swift:172`, `:187-189` |
| LF17 | GET | `/api/v1/entries.json`, `/api/v1/devicestatus.json`, `/api/v1/treatments.json` | entries: `find[date][$gte]=<ms now − 24 h>`, `find[type][$ne]=cal`, `count=400`; devicestatus: as LF6, then LF6′ when empty; treatments: `find[created_at][$gte]=<ISO now − 24 h>`, `count=500` | **exactly 200** | watch app, when the phone's data is stale, at most once a minute | `SF:36-57`, `SF:62-77`, `LoopFollowWatch/WatchSession.swift:20`, `:75-83` |
| LF18 | socket.io | `/socket.io/` at the URL, namespace `/` | handshake `token=<token>`; events below | `connected` event | while "Enable WebSocket" is on and the app runs | `SOCK:100-196` |
| LF19 | GET | `/` (web view) | `token=<token>` | shown as a page | the "Nightscout" tab | `LoopFollow/ViewControllers/NightScoutViewController.swift:40-52` |

Notes on specific calls:

- **Headers:** data reads set no headers at all, only "ignore the local cache" (`NU:150-152`); JSON comes from the
  `.json` suffix. LF2 and LF3 send `Accept: application/json` (`NU:521`, `NU:537`), LF4 `Content-Type:
  application/json` (`NU:553`). LF17 times out after 20 s (`SF:73`); the phone uses the system default.
- **LF1 reads `authorized`** (the JWT and `permissionGroups`) to set "write" and "admin" flags (`NU:245-262`). Those
  flags are stored but read nowhere else (a search for `nsWriteAuth` and `nsAdminAuth` finds only the store and these
  setters), so an answer with `authorized: null` still counts as connected.
- **LF5's `count`** is sized for up to 4 uploaders writing every 5 min (`days × 4 × 24 × 60 / 5`, `CN/BGData.swift:72`,
  `LoopFollow/Helpers/Globals.swift:26`): 1152 for one day, 2304 with "yesterday's line".
- **LF7 and LF8 send `<ISO-s>` dates**: UTC, but with no `Z` and no milliseconds. Pinned Nightscout normalises operands
  on `created_at` with `moment` to UTC ISO with milliseconds (v1-query-062), which reads a zone-less value as the
  server's local time (UTC in the pinned container). t1scout reads an ISO date without offset as UTC (ADR 0006,
  Instant cast), so both give the same instant.
- **LF8 for `Site Change` has no lower bound**: with `created_at` constrained by `$lte`, no 4-day window is added
  (v1-treatments-003), so it asks for the newest site change ever.
- **LF9 uses `/profiles`, not `/profile`**: `/profiles` honours `find` (v1-profile-004), and the `startDate`
  constraint switches off the 4-day window (v1-profile-005). LF10 has no `find`, so it only sees profiles that started
  in the last 4 days.
- **LF14 pages with `$lt`** on `created_at` and stops when a page has fewer than 100 rows
  (`LoopFollow/Treatments/TreatmentsView.swift:1441`, `:1484`).
- **LF19** opens the site's web page in a web view with `?token=`
  (`LoopFollow/ViewControllers/NightScoutViewController.swift:40-50`). On t1scout that is t1scout's own UI, which does
  not sign in with `?token=` (people use passkeys or GitHub, [auth.md](../auth.md)).

### socket.io (LF18)

- Library `socket.io-client-swift` **16.1.1** (`LoopFollow.xcworkspace/xcshareddata/swiftpm/Package.resolved:4-11`).
  Options: compression on, polling allowed (`forceWebsockets(false)`), reconnect every 5 s to 30 s
  (`SOCK:109-116`). No protocol version is set, so the library default applies (U-loopfollow-2).
- The socket URL is the configured site URL; the client connects to the default namespace `/` (`SOCK:122-125`).
- On connect it emits `authorize` `{"client":"LoopFollow","history":1,"secret":<token>}` (no `secret` without a token)
  and listens for `connected` (then "authenticated") and `dataUpdate` (`SOCK:136-196`).
- **`dataUpdate` only triggers REST reads**: a full update (no `delta: true`) reschedules LF5, LF6, LF7 and LF9 at
  once. A delta reschedules LF5 when it has `sgvs` or `mbgs`, LF6 for `devicestatus`, LF7 for `treatments` and LF9 for
  `profiles` (`CN/NightscoutSocketDataHandler.swift:15-46`). The payload's records are not used.
- While the socket is "authenticated", polling slows down (see Scheduling). When it drops, all four reads run at once
  and polling returns to normal (`SOCK:80-95`, `SOCK:143-150`).

## Search filters and t1scout's strict rule

t1scout answers **400** to a `find` on a field it does not map (KD-76, KD-93; [query.md](../v1/query.md),
[treatments.md](../v1/treatments.md), [devicestatus.md](../v1/devicestatus.md), [profile.md](../v1/profile.md)).
Every filter LoopFollow sends:

| Collection | Filter | Sent by | t1scout |
|---|---|---|---|
| entries | `find[date][$gte]`, `find[date][$lte]` (epoch ms) | LF5, LF12, LF17 | mapped (`date`, number) |
| entries | `find[type][$ne]=cal` | LF5, LF12, LF17 | mapped (`type`); `$ne` is allowed (v1-query-041) |
| devicestatus | `find[created_at][$gte]`, `$lte`, `$lt` (ISO) | LF6, LF15, LF16, LF17 | mapped (`created_at`, instant) |
| devicestatus | `find[$or][0][loop][$exists]=true`, `find[$or][1][openaps][$exists]=true` | LF6, LF17 | mapped (`loop`, `openaps`); top-level `$or` and `$exists` allowed (the same form as urchin's, test `pebble_u3_or_exists_matches_either`) |
| treatments | `find[created_at][$gte]`, `$lte`, `$lt` (ISO and ISO-s) | LF7, LF8, LF13, LF14, LF17 | mapped (`created_at`, instant); served behind `v1.treatments.read` (#144) |
| treatments | `find[eventType]=Site Change` / `Sensor Start` / `Insulin Change` | LF8 | mapped (`eventType`); served behind `v1.treatments.read` (#144) |
| profile | `find[startDate][$lte]` (ISO) | LF9 | mapped (`startDate`, instant) |

**No filter LoopFollow sends gets the strict 400.** Other query keys are `count` and `token`. If a 400 did happen,
the phone would not notice the status: the error object fails to decode as an array (LF5, LF9), or arrives as a
dictionary where an array is expected (LF6, LF7), so LoopFollow logs it and keeps its old data
(`NU:77-135`, `CN/Treatments.swift:103-109`, `CN/DeviceStatus.swift:25-28`).

## Fields read

| Call | Fields | Source |
|---|---|---|
| LF1 | `authorized.token`, `authorized.permissionGroups` (optional) | `NU:248-262` |
| LF3, LF4 | `_id`, `name`, `accessToken`, `roles` | `NU:462-472` |
| LF5, LF12, LF17 | `sgv`, else `mbg`, else `glucose` (number, **required**), `date` (number, **required**), `direction`, `source` | `RemoteShared/ShareClientExtension.swift:16-43` |
| LF6 | `pump`, `uploader` (battery), `loop` (Loop), `openaps` (Trio, OpenAPS); the watch reads `loop` or `openaps` the same way | `CN/DeviceStatus.swift:129`, `:192`, `:218`, `:248`, `DSS:37-40` |
| LF7 | `eventType`, `created_at`, `timestamp` (either ISO, epoch ms or `null`), amounts; event types sorted into graphs: `Temp Basal`, `Correction Bolus`, `Bolus`, `External Insulin` (with `automatic`), `SMB`, `Meal Bolus`, `Carb Correction`, `Temporary Override`, `Exercise`, `Temporary Target`, `Note`, `BG Check`, `Suspend Pump`, `Resume Pump`, `Pump Site Change`, `Site Change`, `Sensor Start`, `Insulin Change` | `CN/Treatments.swift:125-186`, `NU:295-319` |
| LF9 | `store` (the entry `default` or `Default`), `defaultProfile`, **`units` (required)**, `startDate`, `created_at`, `bundleIdentifier`, `deviceToken`, `teamID`, `isAPNSProduction`, `expirationDate`, `remoteCommands`, `loopSettings`, Trio's `overridePresets` | `CN/NSProfile.swift:6-149`, `CN/Profile.swift:29-33` |
| LF11 | `dbsize.totalDataSize`, `dbsize.dataPercentage`, `dbsize.details.maxSize` (all optional) | `CN/DBSize.swift:6-27`, `:42-50` |

- **One undecodable record fails the whole answer** of LF5, LF9, LF10 and LF12 (a Swift `Decodable` array,
  `NU:84-104`): an entry without `sgv`/`mbg`/`glucose` or `date`, or a profile without `units`, empties the read.
  `find[type][$ne]=cal` keeps calibration records, which usually carry no glucose value, out of LF5.
- A missing `dbsize` key is fine: the database size pill is hidden (`CN/DBSize.swift:6-12`, `:46-50`).

## Scheduling

All reads run on one task scheduler (`T/TaskScheduler.swift:63-100`).

- **Glucose (LF5)** is timed to the age of the newest reading (`CN/BGData.swift:180-216`): fresh → at
  `300 s − age + bgUpdateDelay` (the next reading is due); 5–7 min old → 5 s; 7–10 min → 30 s; 10–20 min → 60 s;
  ≥ 20 min → 5 min. A fallback of 60 s is set before each run (`T/BGTask.swift:15-20`).
- **Device status (LF6)** uses the same ladder with 310 s − age, 10 s, 30 s, 60 s and 5 min
  (`CN/DeviceStatus.swift:262-289`).
- **Treatments (LF7)** every **2 min** (`T/TreatmentsTask.swift:28-32`). **Profile (LF9)** every **10 min**
  (`T/ProfileTask.swift:24-28`). **Database size (LF11)** every **6 h** (`T/DBSizeTask.swift:9`, `:28`).
- **With the socket "authenticated"** the intervals grow: glucose and device status × 3 (at least 60 s,
  `CN/BGData.swift:212-214`, `CN/DeviceStatus.swift:282-284`), treatments 10 min, profile 30 min.
- Without a URL every task waits 60 s and checks again (for example `T/ProfileTask.swift:17-20`).
- Watch (LF17): at most once a minute when the phone's data is stale, plus a background refresh about every 15 min
  (`LoopFollowWatch/WatchSession.swift:20`, `:75-83`, `:243-248`).

## Error handling

- **Status check (LF1):** 200 → connected; **401** → "A token is required." when no token is set, otherwise "The token
  is invalid."; any other status → "An unknown error occurred."; no connection → network error or "The site was not
  found." (`NU:8-34`, `NU:243-290`). **An empty `?token=` must therefore be read as no credential**: a private site
  answers 401 and LoopFollow asks for a token. A site that answered 200 without a valid credential would look
  connected while every read fails.
- **Data reads on the phone don't look at the HTTP status** (`NU:150-152`): they only try to decode the body. So 401,
  404 or 500 answers show up as decode errors.
- Glucose failure: retry in **10 s**, and a banner; the banner runs LF1 (at most every 5 min) to tell a bad token from a
  broken site (`CN/BGData.swift:108-116`, `LoopFollow/Banner/BannerManager.swift:93-117`).
- Device status failure, or an answer that is not an array: retry in **10 s** (`CN/DeviceStatus.swift:26-41`).
- Treatments, profile and database size failures are logged; the next regular run tries again
  (`CN/Treatments.swift:107-111`, `CN/DBSize.swift:35-37`).
- Watch (LF17): anything but 200 fails the whole standalone read; it keeps the last state
  (`SF:75`, `LoopFollowWatch/WatchSession.swift:86-95`).
- Socket: reconnects every 5–30 s on its own (`SOCK:113-115`); errors only change the shown state (`SOCK:156-160`).

## What t1scout must provide for LoopFollow

- v1 reads with `?token=` auth, at the **host root**: `GET /api/v1/entries.json` (`find[date]`, `find[type][$ne]`,
  `count` up to a few thousand), `/api/v1/devicestatus.json` (`created_at` window, top-level `$or` of `$exists`),
  `/api/v1/treatments.json` (`created_at` windows with and without `Z`, `find[eventType]`; issue #144) and
  `/api/v1/profiles.json` (`find[startDate][$lte]`, `count=1`; every profile needs `units`).
- `GET /api/v1/status.json` that answers **401** to `?token=` with an empty value on a private site, and 200 with a
  valid token. `authorized` may stay `null`.
- A way to get a read-only token into LoopFollow without its token calculation: create it in t1scout and paste it
  (issue #164). Keep the `<name>-<16 hex>` form LoopFollow recognises (U-loopfollow-3).
- Optional: `GET /api/v2/properties/dbsize` (LoopFollow hides the pill without it), and the legacy socket.io `/`
  namespace (`authorize` with `secret`, `connected`, `dataUpdate`). Without the socket LoopFollow polls at its
  normal rate.

## Unknowns

| ID | Question | Why it matters |
|---|---|---|
| U-loopfollow-1 | What does pinned Nightscout answer to `GET /api/v1/status.json?token=` (empty value) with default roles `denied`: 401 like no token, or something else? | LoopFollow sends it on every check without a token; t1scout should answer the same. |
| U-loopfollow-2 | Which Engine.IO / Socket.IO protocol does `socket.io-client-swift` 16.1.1 use when no version option is set (expected: Engine.IO v4, Socket.IO v5), and what does the client do when namespace `/` is refused? | t1scout refuses Engine.IO v3 (KD-85) and does not attach `/`; a refused connect must not turn into a reconnect storm. |
| U-loopfollow-3 | Will t1scout's access tokens have exactly 16 hex characters after the name, and a name without `-`? ([auth.md](../auth.md) says `<name>-<16+ hex>`.) | LoopFollow only splits a pasted `?token=` URL, and only skips its API-secret probe, for that exact form. |
| U-loopfollow-4 | Does pinned Nightscout read a zone-less `created_at` operand (`2026-01-15T08:00:00`) as UTC in the compatibility container? | LF7 and LF8 depend on it; t1scout reads it as UTC. |
| U-loopfollow-5 | Which requests does the LF Hub service send to Nightscout? Its code is not in this repository. | Hub users' Nightscout traffic comes from the hub, not the app. |
