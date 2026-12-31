# Client survey: xDrip4iOS

How xDrip4iOS talks to Nightscout: what it reads, what it writes, how it authenticates and how it reacts to errors.
Summary and comparison with other clients: [README.md](README.md).

## Source

| | |
|---|---|
| Repository | `JohanDegraeve/xdripswift` (branch `master`) |
| Commit | `72aa309a3bb73e23560b384dff52396c5e158e6f` (`72aa309`, committed 2026-11-28) |
| Read on | 2026-12-12 |

Citations are `path:line` in that commit, with these abbreviations:

| Short | Path |
|---|---|
| `NSM` | `xDrip/Managers/Nightscout/NightscoutSyncManager.swift` (uploads, reads, deletes) |
| `NFM` | `xDrip/Managers/Nightscout/NightscoutFollowManager.swift` (follower mode) |
| `NIS` | `xDrip/Managers/Nightscout/NightscoutImportService.swift` (history import) |
| `WAT` | `xDrip Watch App/DataModels/DirectWatchNightscoutUploader.swift` (Apple Watch direct upload) |
| `TE` | `xDrip/Core Data/classes/TreatmentEntry+CoreDataClass.swift` |
| `CN` | `xDrip/Constants/ConstantsNightscout.swift` |

xDrip4iOS (not the Android xDrip+, see [xdrip.md](xdrip.md)) is an **iOS CGM app** that reads sensors directly or
follows other sources, and is also a **Nightscout follower**. It speaks **API v1 only**. As an uploader it writes
entries (`sgv`, `cal`, `mbg`), treatments (POST, PUT, DELETE), uploader devicestatus, and deletes entries by `find`
query. It also reads treatments, devicestatus and profile, can import history, and the Apple Watch app can upload
readings by itself. No socket.io, v2 or v3 use was found.

## Configuration and base URL

- Settings: Nightscout URL, optional port, optional **API secret** and optional **access token**. A trailing
  `/api/v1` typed into the URL is removed
  (`xDrip/SwiftUIViews/Settings/Models/SettingsViewNightscoutSettingsViewModel.swift:517`).
- Uploads, reads and import keep any **sub-path** (`NSM:1329`, `NSM:1721`, `NIS:1189-1190`). The follower keeps
  **only scheme and host**, so it needs Nightscout at the host root (`xDrip/Managers/Nightscout/Endpoint+Nightscout.swift:15-46`,
  `xDrip/Utilities/Network/Endpoint.swift:55-75`).

## Authentication

| Where | How | Source |
|---|---|---|
| uploads, reads, deletes | `api-secret: <SHA-1 hex of API secret>` when a secret is set, **and** `?token=<access token>` when a token is set (both may be sent) | `NSM:1345-1351`, `NSM:1727-1741` |
| follower | `?token=` and/or `api-secret` SHA-1 | `xDrip/Managers/Nightscout/Endpoint+Nightscout.swift:35-38`, `NFM:211-216` |
| settings "verify" button | `GET /api/v1/experiments/test` with `api-secret` SHA-1; with only a token set, the **raw token** in `api-secret` | `…/SettingsViewNightscoutSettingsViewModel.swift:259-274` |

Pinned Nightscout accepts a raw access token in `api-secret` (`auth-secret-010`). The header is sent as
`API-SECRET` in one helper and `api-secret` in the others (`NSM:1346`, `NSM:1740`); header names are
case-insensitive.

## Endpoints

| # | Purpose | Request | When | Source |
|---|---|---|---|---|
| X1 | upload readings | `POST /api/v1/entries`, array of `sgv` entries | new readings (at most one per 4.75 min, 0.75 min with "frequent uploads") | `NSM:1633`, `NSM:1691`, `CN:14`, `CN:17` |
| X2 | upload calibrations | `POST /api/v1/entries`, array of `cal` + `mbg` | after a calibration | `NSM:1959` |
| X3 | delete readings in a window | `DELETE /api/v1/entries.json?find[type]=sgv&find[date][$gte]=<ms>&find[date][$lte]=<ms>` (± 2.4 min around a reading) | a local reading was deleted | `NSM:428-441`, `NSM:831-839` |
| X4 | delete exact readings | `DELETE /api/v1/entries.json?find[type]=sgv&find[date][$in][]=<ms>&…`, up to **50** items per request | rebuilding history at a 5-minute cadence | `NSM:853-863` |
| X5 | uploader status | `POST /api/v1/devicestatus` `{"uploader":{"name":"transmitter","battery":…}}` | transmitter battery changes | `NSM:1461-1479` |
| X6 | treatments: create | `POST /api/v1/treatments` (array of new treatments) | local treatment added | `NSM:1886` |
| X7 | treatments: update | `PUT /api/v1/treatments` (single object with `_id`) | local treatment edited | `NSM:2015`, `NSM:2067` |
| X8 | treatments: delete | `DELETE /api/v1/treatments/<id>` (local id up to the first `-`) | local treatment deleted | `NSM:2088` |
| X9 | sensor start | `POST /api/v1/treatments` `{"_id", "eventType":"Sensor Start", "created_at", "enteredBy"}` | new sensor; LibreLinkUp follower sensor start with a fixed id `6c6c75000000<12 hex of ms>` | `NSM:1495-1502`, `NSM:1522-1531`, `NSM:1549-1554` |
| X10 | download treatments | `GET /api/v1/treatments?find[created_at][$gte]=<ISO now − 24 h>` (no suffix, no `count`) | each sync | `NSM:1215-1217`, `CN:23` |
| X11 | check a treatment still exists | `GET /api/v1/treatments?find[_id]=<id>&count=1` | treatment missing from X10 | `NSM:1276-1278` |
| X12 | profile | `GET /api/v1/profile` (no suffix, no `count`); first element used | at most every 30 s | `NSM:945-953` |
| X13 | device status | `GET /api/v1/devicestatus` (no suffix, no `count`); newest by `created_at` used | each sync | `NSM:1009-1015` |
| X14 | credential check | `GET /api/v1/experiments/test` | settings changed | `NSM:2101-2117` |
| X15 | follower | `GET /api/v1/entries/sgv.json?count=<n>&find[date][$gte]=<ms>` | every 15 s schedule, or keep-alive heartbeat | `xDrip/Managers/Nightscout/Endpoint+Nightscout.swift:30-45`, `NFM:196-216`, `NFM:312-321` |
| X16 | history import | `GET /api/v1/entries/sgv.json`, `treatments.json`, `devicestatus.json` with `find[date]` or `find[created_at]` `$gte`/`$lt` and `count` 2000/1000/1000; `GET /api/v1/profile` | user starts an import | `NIS:469-471`, `NIS:982-1048`, `NIS:1072` |
| X17 | watch upload | `POST /api/v1/entries` with a one-element array, then if needed `GET /api/v1/entries?find[date][$gte]=<ms−1500>&find[date][$lte]=<ms+1500>&count=100` (no suffix) to read it back | watch-owned readings | `WAT:244`, `WAT:352-363`, `WAT:388-403` |

Notes on specific calls:

- **Entry `_id` is not hex.** Readings and calibrations carry a random 24-character alphanumeric `_id`
  (`xDrip/Utilities/UniqueId.swift:18-25`, `xDrip/Core Data/classes/BgReading+CoreDataClass.swift:75`). Pinned
  Nightscout drops a non-hex `_id` on entries (`v1-entries-054`), so the stored `_id` differs from xDrip4iOS's.
  The watch upload instead uses 24 hex characters from a SHA-256 of the sample id (`WAT:514-516`).
- **X4 sends up to 50 `$in` items.** That is more than 20, the case the v1 spec leaves open for `qs` array limits
  (`docs/api/v1/query.md`, open point after `v1-query-113`). See U-xdrip4ios-1.
- **X3/X4 read `n` or `deletedCount`** from the delete answer (`NSM:9-20`); pinned Nightscout sends both
  (`v1-entries-073`).
- **X10–X13, X16 profile and X17 have no `.json` suffix.** They send `Accept: application/json` (`NSM:1343`,
  `NIS:1201`, `WAT:397`), which makes pinned Nightscout answer JSON (`v1-entries-020`).
- **X12 and X13 send no `count`,** so they get Nightscout's defaults: the 10 newest profiles and devicestatus of the
  last days (`v1-profile-001`, `v1-devicestatus-001`, `v1-devicestatus-003`).

## Fields written

| Record | Fields | Source |
|---|---|---|
| `sgv` entry | `_id`, `device`, `date` (ms), `dateString`, `sysTime` (both ISO), `type`, `sgv` (integer mg/dL), `direction`, `filtered`, `unfiltered`, `noise: 1` | `xDrip/Managers/Nightscout/BgReading+Nightscout.swift:8-20` |
| `cal` / `mbg` entry | `_id`, `device`, `date`, `dateString`, `sysTime`, `type`; `cal`: `slope`, `intercept`, `scale: 1`; `mbg`: `mbg` | `xDrip/Managers/Nightscout/Calibration+Nightscout.swift:16-43` |
| watch `sgv` entry | `_id` (24 hex), `date`, `dateString`, `sysTime`, `type`, `sgv`, `direction`, `device` | `WAT:60-66` |
| treatment | `enteredBy`, **`eventTime`** (ISO; Nightscout turns it into `created_at`, `v1-treatments-023`), `_id`, `eventType`; per type `insulin` (`Bolus`), `carbs` (`Carbs`), `duration` (`Exercise`), `glucose` + `glucoseType` + `units: "mg/dl"` (`BG Check`), `rate` + `duration` (`Temp Basal`), `notes` (`Note`, basal injection; the latter also sets `created_at`); a downloaded treatment keeps its Nightscout `eventType` | `TE:172-240` |

## Error handling

- Any status outside 200–299 is a failure (`NSM:1357`, `NSM:1789`). **Exception: HTTP 500 with
  `description.code == 66`** (MongoDB "immutable field", from re-sending an existing `_id`) counts as success
  (`NSM:1790-1807`).
- The watch uploader treats 401/403 as an authentication failure, otherwise checks the POST response for its own
  `_id`, and falls back to the read-back X17 (`WAT:299-308`).
- Import: 401/403 stop it, 404 is reported, 429 is retried honouring `Retry-After` in seconds (`NIS:1137-1141`,
  `NIS:1208-1210`).

## What t1scout must provide for xDrip4iOS

- v1 entries POST (arrays, non-hex `_id` dropped like `v1-entries-054`) and DELETE by `find` with `$in` lists of up
  to 50 items and numeric `date` bounds.
- v1 treatments POST/PUT/DELETE by id, `eventTime` handling, and GET without suffix honouring `Accept`.
- `GET /api/v1/profile` and `GET /api/v1/devicestatus` without suffix; `GET /api/v1/experiments/test`.
- `api-secret` as SHA-1 of the secret **or the raw access token**, plus `?token=` on the same request.
- Never answer a re-sent `_id` with something xDrip4iOS reads as a hard failure: a 2xx, or a 500 with
  `description.code` 66 like Nightscout.

## Unknowns

| ID | Question | Why it matters |
|---|---|---|
| U-xdrip4ios-1 | With 21–50 `find[date][$in][]` items, does pinned Nightscout still parse an array (and delete exactly those entries), or does `qs` turn it into an object? | X4 might delete nothing, or fail, on Nightscout. t1scout must match. |
| U-xdrip4ios-2 | What exactly does pinned Nightscout answer when an entry or treatment is re-sent with the same `_id`: 200, or 500 with `description.code: 66`? | xDrip4iOS only treats the 500 form as success; other errors are retried forever. |
| U-xdrip4ios-3 | `GET /api/v1/experiments/test` with a raw access token in `api-secret`: 200 in pinned Nightscout? **Settled:** a `readable` token gets **401** (case `auth-v1-020-token-in-api-secret`): the check needs `*`, which only the `admin` role grants (auth-v1-020). t1scout answers 200 for any valid token ([ADR 0005](../../adr/0005-roles-and-permissions.md) §6), behind `v1.experiments.test` plus group `api-secret` and `api-secret.header` ([legacy-flags.md](../legacy-flags.md)). | Settings check for token-only users. |
