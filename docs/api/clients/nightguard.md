# Client survey: Nightguard

How Nightguard talks to Nightscout: what it reads, what it writes, how it authenticates and how it reacts to
errors. Summary and comparison with other clients: [README.md](README.md).

## Source

| | |
|---|---|
| Repository | `nightscout/nightguard` (branch `master`) |
| Commit | `b98f4c7e64a41205ed1dbd28fe142f608df399ed` (`b98f4c7`, committed 2026-12-06) |
| Read on | 2026-12-12 |

Citations are `path:line` in that commit, with these abbreviations:

| Short | Path |
|---|---|
| `NS` | `nightguard/external/NightscoutService.swift` (HTTP client and every data request) |
| `UDR` | `nightguard/repository/UserDefaultsRepository.swift` (base URL, token, v1 URLs) |
| `RDP` | `nightguard/report/ReportDataProvider.swift` (report downloads) |

Nightguard is a **follower** (a glucose display and alarm app for iPhone, Apple Watch, widgets and CarPlay). It
mostly reads. It writes a few careportal-style treatments (temporary targets, carbs, site/sensor/battery
changes). It prefers **API v3** (with a JWT from the **API v2** token exchange) and **falls back to API v1** on
older or locked-down servers. It also reads **`/api/v2/properties`**. The watch app and widgets use the same
`NightscoutService` code. No socket.io use was found, and no `api-secret` header is ever sent.

## Configuration and base URL

- Settings: Nightscout URL and an optional **access token**. A `token=` prefix and a `token` query parameter
  in the URL are moved into the token store (`UDR:223-226`, `UDR:229-244`). A setting can force API v1 only
  (`NS:176-181`).
- v3 and v2 URLs: the base URL without the `token` parameter, plus the path, **keeping any sub-path**
  (`NS:689-697`, `UDR:195-201`).
- v1 URLs: base URL + path + query, with **`token=<access token>`** appended when a token is set (`UDR:265-290`).

## Authentication

| API | How | Source |
|---|---|---|
| v3 | `Authorization: Bearer <jwt>`. The JWT comes from `GET /api/v2/authorization/request/token=<access token>`. **The literal `token=` is part of the path.** Nightguard reads `token` from the answer and its expiry from the JWT's `exp` claim, caches it per URL and token, and refreshes it 60 s before expiry. | `NS:497-557`, `NS:515`, `NS:573-585`, `NS:145` |
| v3 without token | no `Authorization` header | `NS:331-350` |
| v1 and `/api/v2/properties` | `?token=<access token>` query parameter (none without a token) | `UDR:284-287`, `NS:1708` |

- **The `token=` path prefix works against pinned Nightscout by accident.** The route takes the whole segment
  as the token (`lib/authorization/endpoints.js:31-32`), and the lookup only compares the part after the last
  `-` with each subject's digest (`lib/authorization/storage.js:377-387`). `token=reader-0123456789abcdef`
  therefore matches like `reader-0123456789abcdef`. t1scout must accept the `token=` prefix in this path.
- When a v3 request with a JWT gets **401**, Nightguard drops the cached JWT, gets a new one and retries
  **once** (`NS:379-382`).
- Without a token, pinned Nightscout answers every v3 data request with **401** (`lib/api3/security.js:21-32`).
  Nightguard then repeats the GET on v1 (`NS:333-349`, `NS:656-672`). So each read on a token-less setup costs
  two requests.

## Choosing v3 or v1

1. Unless "force v1" is on, the first request per base URL calls **`GET /api/v3/version`** without auth
   (`NS:256-313`). 2xx means v3 is supported, **404/405** means it isn't, and both answers are cached for the
   app's lifetime (`NS:298-305`). Any other status is an error. A network failure counts as "unsupported" for
   GETs (`NS:280-290`). Pinned Nightscout serves `/api/v3/version` without auth (`lib/api3/specific/version.js:11-16`).
2. v3 supported: the v3 request is sent. A **GET** falls back to its v1 counterpart on **404/405**, on 401 when
   no token is set, and on network failures (`NS:656-683`). Writes never fall back after a v3 attempt.
3. v3 unsupported: the v1 counterpart is sent directly, writes included (`NS:199-209`).
4. v3 responses are unwrapped: when the body is an object with `result`, only `result` is used (`NS:486-495`).

All requests send `Accept: application/json` (plus `Content-Type: application/json` with a body), ignore the
local cache, and time out after 20 s by default (`NS:133`, `NS:699-710`).

## Endpoints

Each logical request lists its v3 form and its v1 fallback. "Query" shows v3 keys; v1 uses `find[...]` forms.

| # | Purpose | v3 request | v1 request (fallback or direct) | When | Source |
|---|---|---|---|---|---|
| N1 | detect v3 | `GET /api/v3/version` | none | first request per server | `NS:256-313` |
| N2 | JWT | `GET /api/v2/authorization/request/token=<token>` | none | before v3 calls when a token is set and no valid JWT is cached | `NS:497-557` |
| N3 | current glucose | `GET /api/v3/entries?limit=2&sort$desc=date&fields=identifier,_id,date,dateString,sgv,direction,units` | `GET /api/v1/entries.json?count=2` | when the newest reading is older than 5 min (1 min with "check every minute") | `NS:1602-1640`, `nightguard/app/NightscoutData.swift:169-175` |
| N4 | entries stream (last 48 h) | `GET /api/v3/entries?date$gte=<ms>&sort$desc=date&type$in=sgv\|mbg&limit=500&fields=…` | `GET /api/v1/entries.json?count=500` | at most every 5 min, or when forced | `NS:874-938`, `nightguard/external/NightscoutCacheService.swift:421`, `:438-455` |
| N5 | latest entries (hybrid) | `GET /api/v3/entries?sort$desc=date&type$in=sgv\|mbg&limit=<2…100>&fields=…` | `GET /api/v1/entries.json?count=<n>` **sent in parallel** with v3; results merged; 8 s deadline | display refresh | `NS:947-1022` |
| N6 | chart preview | `GET /api/v3/entries?limit=20&sort$desc=date&fields=date,sgv` | `GET /api/v1/entries.json?count=20` | watch and complications | `NS:824-858` |
| N7 | time range (day charts, statistics) | `GET /api/v3/entries?date$gte=<ms>&date$lt=<ms>&sort$desc=date&type$in=sgv\|mbg&fields=…[&skip=<n>]`, no `limit` | `GET /api/v1/entries.json?find[date][$gte]=<ms>&find[date][$lt]=<ms>&count=1440` | yesterday/today charts, statistics; up to 32 pages | `NS:1150-1300` |
| N8 | units | none | `GET /api/v1/status.json` → `settings.units` | app start and refresh | `NS:1066-1116` |
| N9 | IOB, COB, battery, delta | none | `GET /api/v2/properties?token=…` → `upbat.display`, `iob.display`, `cob.display`, `delta.mgdl`, `delta.display` | with N3 (optional; errors ignored) | `NS:1707-1753` |
| N10 | last care event | `GET /api/v3/treatments?eventType$eq=<type>&created_at$gte=<ISO>&sort$desc=created_at&limit=1&fields=created_at,date` | `GET /api/v1/treatments?find[eventType]=<type>&find[created_at][$gte]=<ISO>&count=1` | care view: sensor, site and pump battery age | `NS:1885-1936` |
| N11 | active temporary target | same as N10 with `eventType$eq=Temporary Target`, no `fields` | same as N10 | care view | `NS:1938-1984` |
| N12 | today's carbs and boluses | `GET /api/v3/treatments?created_at$gte=<ISO start of day>&eventType$in=Carb Correction\|Meal Bolus\|Correction Bolus\|Bolus Wizard&sort$desc=created_at&limit=500` | `GET /api/v1/treatments.json?find[created_at][$gte]=<ISO>&count=500` | main screen | `NS:2133-2191` |
| N13 | pump status | none | `GET /api/v1/devicestatus.json?count=5` → `pump.reservoir`, `pump.extended.{ActiveProfile, BaseBasalRate, TempBasalAbsoluteRate, TempBasalRemaining}` | main screen | `NS:2084-2127` |
| N14 | create treatment | `POST /api/v3/treatments` (one object) | `POST /api/v1/treatments?now=…` (only when v3 is unsupported) | user action; **requires a token** | `NS:2045-2080` |
| N15 | report: entries/treatments | `GET /api/v3/{entries\|treatments}?<date field>$gte=…&<date field>$lt=…&sort$desc=<date field>&limit=1000[&type$in=sgv\|mbg][&skip=<n>]` | `GET /api/v1/{entries\|treatments}.json?find[<date field>][$gte]=…&find[<date field>][$lt]=…&count=1000` | PDF report | `RDP:78-115` |
| N16 | report: profiles | none | `GET /api/v1/profile.json?count=1000[&find[startDate][$lt]=<ISO>]` | PDF report | `RDP:148-192` |

Notes on specific calls:

- **Numbers in queries can carry a `.0`.** N7 builds `find[date]` and `date$gte` from a `Double`
  (`NS:1156-1160`, `NS:1174-1175`), for example `1768464000000.0`. Pinned Nightscout parses both as numbers
  (v1: `v1-entries-006`; v3: `parseFloat` in `lib/api3/generic/search/input.js:15-17`). The report (N15) formats
  them without a fraction (`RDP:97-98`).
- **`$in` uses `|`** as the separator (`sgv|mbg`). Pinned Nightscout splits on `|`
  (`lib/api3/storage/mongoCollection/utils.js:67-72`).
- **N7 sends no `limit`**, so pinned Nightscout uses its maximum, `API3_MAX_LIMIT` = 1000
  (`lib/api3/generic/collection.js:76-78`, `lib/api3/const.json:6`). Nightguard pages with `skip`, or for v1 by
  lowering `find[date][$lt]` to the oldest timestamp so far (`NS:1248-1257`). It stops when a page reaches the
  start, after 32 pages, or when a page doesn't go further back (`NS:1293-1300`).
- **N16 pages with `find[startDate]` on `/api/v1/profile`, which ignores `find`** (`v1-profile-001`). The
  second page then repeats the first, and Nightguard aborts with "Nightscout stopped advancing through report
  data" (`RDP:175-178`). That happens whenever the first page doesn't reach the report start (U-nightguard-3).
  When the very first request fails, the report goes on without profiles (`RDP:165-168`).
- **N14 v1 fallback** adds a `now` query parameter whose value is `String(describing:)` of a function value, not a
  timestamp (`NS:2066`). It isn't a `find` key, so the v1 spec gives it no meaning.
- Responses are filtered on the client again: entries outside the requested range, treatments older than the
  cut-off or of other event types are dropped (`NS:1208-1239`, `NS:1916-1924`, `NS:2168-2181`).

## Fields written (N14)

| Action | Fields | Source |
|---|---|---|
| every treatment | `date` (ms), `mills` (ms), `created_at` (ISO), `app: "nightguard"`, `enteredBy: "nightguard"`, plus the fields below. **No `identifier`, no `utcOffset`.** | `NS:2055-2060` |
| temporary target | `eventType: "Temporary Target"`, `duration` (min), `reason`, `targetBottom`, `targetTop` (same value), `units: "mg/dl"` | `NS:1986-1995` |
| cancel temporary target | `eventType: "Temporary Target"`, `duration: 0`, `reason: "Canceled"` | `NS:1998-2004` |
| carbs | `eventType: "Carb Correction"`, `carbs`, `duration: 0` | `NS:2016-2022` |
| site / sensor / pump battery change | `eventType` `Site Change` / `Sensor Change` / `Pump Battery Change`, `notes: ""`, `carbs: null`, `insulin: null` | `NS:2024-2043`, `NS:815-820` |

v3 `POST` in pinned Nightscout fills in what Nightguard leaves out. `utcOffset` comes from parsing `date`
(`lib/api3/generic/collection.js:176-189`), and `identifier` is computed from `device` + `date` + `eventType`
(`lib/api3/shared/operationTools.js:97-126`, called at `lib/api3/generic/create/operation.js:35-37`). Then
`date`, `utcOffset` and `app` pass validation (`lib/api3/shared/operationTools.js:56-89`). Nightguard sends no
`device`, so the key starts with `undefined_`. Two creates with the same `date` and `eventType` therefore
deduplicate (`lib/api3/generic/create/operation.js:43-53`).

The temporary target is always sent in **mg/dL** with `units: "mg/dl"` (lower-case `l`), whatever the display
unit (`NS:1986-1995`).

## Fields read

- Entries (N3–N7, N15): `date`, falling back to `dateString`, then `mills`. Numbers below 10^11 are treated as
  seconds. ISO strings are parsed with or without milliseconds. `{"$date": …}` and `{"$numberLong": …}` are
  accepted too (`NS:1368-1401`). Then `sgv`, `mbg`, `type`, `direction`, `units`, `identifier`, `_id`
  (`NS:1024-1055`). Records without a timestamp are skipped.
- Treatments (N10–N12): `created_at`, falling back to `mills`, then `date` (`NS:1406-1411`), plus `eventType`,
  `carbs`, `insulin`, `targetTop`, `targetBottom`, `duration`.
- Status (N8): `settings.units`. An array answer is also accepted (first item's `units`) (`NS:1104-1116`).

## Scheduling

- The main screen runs a **30 s** timer (`nightguard/viewmodel/MainViewModel.swift:168`, `:289-297`). It fetches
  current data only when the newest reading is older than **5 min** (1 min with "check BG every minute")
  (`nightguard/app/NightscoutData.swift:169-175`, `nightguard/external/NightscoutCacheService.swift:368-373`).
- The entries stream (N4) is refreshed at most every 5 min unless forced
  (`nightguard/external/NightscoutCacheService.swift:421`, `:448-455`).
- Background refresh, watch and widgets call the same functions on their own schedules
  (`nightguard/app/BackgroundUpdateCoordinator.swift`, `nightguard Widget Extension/NightguardTimelineProvider.swift`).

## Error handling

- v3 → v1 fallback rules are listed above. A JWT request that fails, or a 401 after the one retry, is reported to
  the user with the failing stage (version, JWT, renew, retry, legacy) (`NS:63-127`, `NS:353-405`).
- N9 (properties) is optional: any error is logged and ignored (`NS:1714-1735`).
- N14 errors are shown to the user as the error text. Nothing is retried (`NS:2072-2079`).

## What t1scout must provide for Nightguard

- `GET /api/v3/version` without auth, answering 2xx (or 404 to force v1).
- `GET /api/v2/authorization/request/token=<token>`, i.e. tolerate the `token=` prefix in the path segment.
- v3 `entries` and `treatments` search: `limit`, `skip`, `sort$desc`, `fields`, `date$gte`/`$lt` (also with a
  `.0` fraction), `type$in` and `eventType$in` with `|`, `eventType$eq`, `created_at$gte` (ISO). Default limit
  1000 when none is given. Answer 401 to requests without a token. Results wrapped in `{ "result": [...] }`.
- v3 `POST /api/v3/treatments` that fills in a missing `identifier` and `utcOffset`.
- v1 fallbacks with `?token=` auth: `entries.json` (`count`, `find[date][$gte]`/`$lt`), `treatments` and
  `treatments.json` (`find[eventType]`, `find[created_at][$gte]`), `devicestatus.json?count=5`, `status.json`,
  `profile.json`, `POST /api/v1/treatments`.
- `GET /api/v2/properties` with at least `upbat`, `iob`, `cob` and `delta` (optional for Nightguard, but shown
  on the main screen). It needs `api:entries:read` and `api:treatments:read` in pinned Nightscout
  (`lib/api2/properties.js:44-45`).

## Unknowns

| ID | Question | Why it matters |
|---|---|---|
| U-nightguard-1 | Does pinned Nightscout really answer `GET /api/v2/authorization/request/token=<token>` with a JWT for a real token? The code path says yes (last `-` segment); confirm with a case, including tokens whose name contains `-`. | If not, every Nightguard v3 request with a token fails. |
| U-nightguard-2 | Which `/api/v2/properties` keys and shapes (`upbat.display`, `iob.display`, `cob.display`, `delta.mgdl`, `delta.display`) does pinned Nightscout return, and with which plugins enabled? | Needed to specify `/api/v2/properties`, which no spec covers yet. |
| U-nightguard-3 | Confirm that the N16 profile paging fails against pinned Nightscout (`/profile` ignores `find[startDate]`), i.e. reports covering only part of the profile history error out. | t1scout should reproduce Nightscout here, not "fix" the paging. |
| U-nightguard-4 | Does the v3 entries search accept `fields` with `_id` and `mills`, and return them? | Nightguard asks for both; `mills` is a fallback timestamp. |
