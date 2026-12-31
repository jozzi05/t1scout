# Client survey: Loop

How Loop talks to Nightscout: what it sends, what it reads, how it authenticates and how it reacts to errors.
Summary and comparison with other clients: [README.md](README.md).

## Source

Loop's Nightscout support is split over several repositories. The app decides *when* to upload, the
**NightscoutService** plugin decides *what* to upload, and **NightscoutKit** makes the HTTP requests.

| Repository | Branch | Commit | Committed |
|---|---|---|---|
| `LoopKit/Loop` | `dev` | `70b68bf4a639f496b5a85be2d3da1399cd47ff42` (`70b68bf`) | 2026-12-12 |
| `LoopKit/NightscoutService` | `dev` | `00276930cecd849bc0683e8719804cc61d06f94d` (`0027693`) | 2026-12-07 |
| `LoopKit/NightscoutKit` | `main` | `ece8646e2b51594a9ab3a693f06cb75b91386ed9` (`ece8646`) | 2026-12-06 |
| `LoopKit/LoopOnboarding` | `dev` | `591338b7ad355e8f5caf846ad909ad7339b78ad5` (`591338b`) | 2026-12-07 |

Read on 2026-12-12. Each repository was read at its default branch head. A Loop build pins these plugins as
submodules of `LoopKit/LoopWorkspace`, which may point at other commits (U-loop-1).

Citations are `path:line` in those commits, with these abbreviations:

| Short | Path |
|---|---|
| `NK` | NightscoutKit `Sources/NightscoutKit/NightscoutClient.swift` (every HTTP request) |
| `NKM/` | NightscoutKit `Sources/NightscoutKit/Models/` |
| `NSV` | NightscoutService `NightscoutServiceKit/NightscoutService.swift` |
| `NSX/` | NightscoutService `NightscoutServiceKit/Extensions/` |
| `RDSM` | Loop `Loop/Managers/RemoteDataServicesManager.swift` |

Loop is an **uploader**. Apart from one optional read while setting up the app, it doesn't read data back from
Nightscout. It uses **API v1 only**, with the `api-secret` header. No socket.io, API v2 or API v3 use was found.

Out of scope:

- **Remote commands** (remote bolus, carbs, overrides) reach Loop as Apple push notifications. Pinned Nightscout
  sends them from its own server: it reads `loopSettings.deviceToken` and `loopSettings.bundleIdentifier` from the
  newest profile (`lib/server/loop.js:31-45`, `:130-139`). Loop only provides those two fields through the
  profile upload (L7). The sending side (`POST /api/v2/notifications/loop`, `NK:20`, `NK:336-394`) is in
  NightscoutKit for caregiver apps. Loop, NightscoutService and LoopOnboarding never call it.
- NightscoutKit also has fetch functions for entries, treatments, devicestatus and `/profiles` (`NK:184-331`) and a
  profile `PUT` (`NK:411-420`). Loop, NightscoutService and LoopOnboarding have no callers for them. They are
  library code for other apps and aren't surveyed here.

## Configuration and base URL

- Settings: site URL and API secret, stored in the keychain (`NSV:146-161`, `NSV:615-635`). Uploads only run when
  both are set and the secret isn't empty (`NSV:58-66`, `NSV:112`).
- Request URLs keep only **scheme, host and port** of the site URL. Any sub-path is dropped, so Nightscout
  must be served at the host root (`NK:43-51`).

## Authentication

- `api-secret: <SHA-1 hex of the entered secret>` on every request when the secret isn't empty (`NK:524-526`,
  `NK:609-611`, `NK:702-704`). No `token` query parameter or `Authorization` header is ever sent.
- An access token typed into the secret field also works against pinned Nightscout. Nightscout looks the
  `api-secret` value up as a token (`lib/authorization/index.js:201-205`) and matches it against the SHA-1 of each
  subject's token (`lib/authorization/storage.js:290`, `:386`). So `api-secret` may carry the SHA-1 of an access
  token, not only of `API_SECRET`.

## Endpoints

Every response must be exactly **200**. Anything else is a failure (`NK:545-548`, `NK:576-579`, `NK:620-622`). All
requests send `Content-Type: application/json` and `Accept: application/json` (`NK:522-523`).

| # | Method | Path | Body | Response used | When | Source |
|---|---|---|---|---|---|---|
| L1 | GET | `/api/v1/experiments/test` | none | status only: 200 = OK, **401** = "unauthorized", other = HTTP error with body | when the user checks the credentials (setup and settings screens) | `NK:692-725`, `NSV:114-122` |
| L2 | POST | `/api/v1/entries` | JSON **array** of entries (`sgv` or `mbg`) | array length | new glucose samples | `NSV:324-341`, `NSX/NightscoutUploader.swift:79-93`, `NK:669-671` |
| L3 | POST | `/api/v1/treatments` | JSON **array** of treatments | array length and each `_id` | new carbs, doses, pump events, CGM events, overrides, workouts, remote-command errors | `NK:62-68`; callers below |
| L4 | PUT | `/api/v1/treatments` | **one treatment object** per request, with a 24-hex `_id` | status only | changed carb entries | `NSX/NightscoutUploader.swift:30-50`, `NK:74-100` |
| L5 | DELETE | `/api/v1/treatments/{id}` | none | status only | deleted carbs and doses (24-hex `_id`), deleted overrides and workouts (UUID) | `NK:106-156`, `NK:430-445` |
| L6 | POST | `/api/v1/devicestatus` | JSON **array** of statuses | array length | after each loop cycle and each bolus decision | `NSV:283-322`, `NK:646-648` |
| L7 | POST | `/api/v1/profile` | JSON **array** of profile sets | array length | when therapy settings change | `NSV:375-419`, `NK:407-409` |
| L8 | GET | `/api/v1/profile/current` | none | one profile-set object | optional: during onboarding, to import therapy settings | `NK:166-182`, `NSV:421-440`, LoopOnboarding `LoopOnboardingKitUI/View Controllers/OnboardingUICoordinator.swift:324-325` |

L1 needs the `authorization:debug:test` permission in pinned Nightscout (`lib/api/experiments/index.js:11-13`,
mounted at `lib/api/index.js:38`), specified as [auth-v1-020](../auth.md#get-apiv1experimentstest). t1scout lets any valid
credential pass ([ADR 0005](../../adr/0005-roles-and-permissions.md) §6) behind the legacy flag `v1.experiments.test`;
Loop sends the credential in `api-secret`, so the server also needs group `api-secret` and `api-secret.header`
([legacy-flags.md](../legacy-flags.md)).

### POST responses must match the request

For L2, L3, L6 and L7, Loop requires the response to be a JSON array **with the same number of items as the
request**. Otherwise the upload fails and is retried later (`NK:485-491`). Loop reads each item's `_id` and keeps
it as the Nightscout id of that record. An item without `_id` is accepted and stored as `"NA"` (`NK:493-505`). An
empty response body counts as an empty array, so it fails for a non-empty request (`NK:550-553`).

Pinned Nightscout answers every POST with the stored documents in request order (`v1-entries-055`,
`v1-treatments-032`, `v1-devicestatus-026`, `v1-profile-024`). One exception breaks the length rule:
`v1-treatments-031` splits a treatment with `preBolus` and `carbs` into two. Loop never sends `preBolus`.

### Treatment ids

Loop maps its own sync identifiers to Nightscout `_id`s with a local cache that keeps entries for 24 h
(`NSV:26`, `NSV:42-51`, NightscoutService `NightscoutServiceKit/ObjectIdCache.swift:61-63`):

| Record | Created with | Updated with | Deleted with | Source |
|---|---|---|---|---|
| Carbs | L3, no `_id`; the returned `_id` is cached | L4 with the cached `_id` | L5 with the cached `_id` | `NSV:206-245`, `NSX/NightscoutUploader.swift:14-73`, `NSX/SyncCarbObject.swift:15-24` |
| Doses (bolus, temp basal) | L3, no `_id` (deliberately commented out), `syncIdentifier` set | L3 again (same `syncIdentifier`) | L5 with the cached `_id` (only for non-mutable doses) | `NSV:249-281`, `NSX/NightscoutUploader.swift:120-170`, `NSX/DoseEntry.swift:31-32` |
| Overrides | L3 with **`_id` = the override's UUID** | delete + create | L5 with the UUID | `NSV:166-196`, `NSX/OverrideTreament.swift:62` |
| Workouts (`Exercise`) | L3 with **`_id` = the workout UUID** | none | L5 with the UUID | `NSV:448-473`, `NSX/StoredWorkout.swift:15` |
| Pump events, CGM events | L3, no `_id` | none | none | `NSV:345-373`, `NSV:475-490`, `NSX/PersistedPumpEvent.swift`, `NSX/PersistedCgmEvent.swift` |

What pinned Nightscout does with this (v1 spec):

- A UUID in `_id` is dropped and moved to `identifier` when `UUID_HANDLING` is on (the default)
  (`v1-treatments-029`). `DELETE /treatments/<uuid>` then matches `identifier` (`v1-treatments-050`,
  `v1-query-071`). With `UUID_HANDLING` off, overrides and workouts can't be deleted (U-loop-2).
- Re-sent doses replace the stored one, matched by `created_at` + `eventType` + `syncIdentifier`
  (`v1-treatments-027`, rule 3).
- Overrides and workouts are deleted before they are re-created (`NSV:176-183`, `NSV:458-463`). The delete may
  name an id that doesn't exist yet, and must still answer 200 (`v1-treatments-052`).

## Fields written

All timestamps are ISO-8601 UTC **without fractional seconds** (`2026-01-15T08:00:00Z`)
(`NightscoutKit Sources/NightscoutKit/Extensions/TimeFormat.swift:12-17`, `.../Extensions/ISO8601DateFormatter.swift:14-19`).

| Call | Fields | Source |
|---|---|---|
| L2 | `date` (ms, a Double, may have a fraction), `dateString`, `device` (CGM name or `loop://<phone name>`), `type: "sgv"` + `sgv`, or `type: "mbg"` + `mbg` for user-entered values (mg/dL), optional `trend` (number), `direction`, `condition`, `trendRate`, `isCalibration`, `isBackfill`, `receivedTime` | `NKM/GlucoseEntry.swift:109-142`, `NSX/StoredGlucoseSample.swift:14-50` |
| L3/L4 base | `created_at`, `timestamp` (both ISO), `enteredBy` (`loop://<phone name>`, `Loop`, or `Loop (via remote command)`), optional `_id`, `notes`, `eventType`, `insulinType`, `syncIdentifier` | `NKM/Treatments/NightscoutTreatment.swift:108-123` |
| L3 event types | `Correction Bolus`, `Carb Correction`, `Temp Basal`, `Temporary Override`, `Meal Bolus`, `BG Check`, `Note`, `Sensor Start`, `Site Change`, `Exercise` | `NKM/Treatments/NightscoutTreatment.swift:18-27` |
| L3 bolus | `insulin`, `programmed`, `unabsorbed`, `duration` (min), `automatic`, `bolusOrigin` | `NKM/Treatments/BolusNightscoutTreatment.swift:63-68` |
| L3 temp basal | `rate`, `absolute`, `duration` (min), `amount`, `automatic`, `reason` | `NKM/Treatments/TempBasalNightscoutTreatment.swift:64-69` |
| L3/L4 carbs | `carbs`, `absorptionTime` (min), optional `glucose`, `foodType`, `userEnteredAt`, `userLastModifiedAt` | `NKM/Treatments/CarbCorrectionNightscoutTreatment.swift:87-103` |
| L3 override | `duration` (min) or `durationType: "indefinite"`, `reason`, `insulinNeedsScaleFactor`, `remoteAddress`, `correctionRange` ([low, high]) | `NKM/Treatments/OverrideTreatment.swift:67-76` |
| L6 | `device`, `created_at`, optional `pump` (`clock`, `pumpID`, `manufacturer`, `model`, `iob`, `battery`, `suspended`, `bolusing`, `reservoir`, `secondsFromGMT`, `reservoir_display_override`), `uploader` (`name`, `timestamp`, `battery`, `isCharging`, `timeZone`), `loop` (`name`, `version`, `timestamp`, `iob`, `cob`, `predicted`, `automaticDoseRecommendation`, `recommendedBolus`, `bolusCalculation`, `enacted`, `failureReason`, `failureCode`, `rileylinks`, `currentCorrectionRange`, `forecastError`, `algorithmExperiments`, `testingDetails`, `build`), `radioAdapter`, `override` (`timestamp`, `active`, `name`, `currentCorrectionRange`, `duration`, `multiplier`), `identifier` | `NKM/DeviceStatus.swift:34-65`, `NKM/PumpStatus.swift:52-62`, `NKM/UploaderStatus.swift:42-54`, `NKM/LoopStatus.swift:62-123`, `NKM/OverrideStatus.swift:33-49` |
| L7 | `defaultProfile`, `startDate` (ISO), `mills` (**string** of ms), `units`, `enteredBy`, `loopSettings` (`dosingEnabled`, `overridePresets`, `minimumBGGuard`, `scheduleOverride`, `preMealTargetRange`, `maximumBasalRatePerHour`, `maximumBolus`, `deviceToken`, `dosingStrategy`, `bundleIdentifier`), `store` (named profiles: `dia`, `carbs_hr: "0"`, `delay: "0"`, `timezone`, `target_low`, `target_high`, `sens`, `basal`, `carbratio` as `{time, value, timeAsSeconds}` lists, `units`), optional `isAPNSProduction`, `timeZone`. No `_id`. | `NKM/ProfileSet.swift:35-43`, `:81-95`, `:147-173`, `NKM/LoopSettings.swift:41-58` |

Notes:

- L6 is only sent for decisions with the reasons `updateRemoteRecommendation`, `normalBolus`, `simpleBolus` and
  `watchBolus`. Each one is paired with the last `loop` decision (`NSV:292-305`). Loop stores an
  `updateRemoteRecommendation` decision after **every** loop cycle, so Nightscout gets one status per cycle
  (`Loop/Managers/LoopDataManager.swift:457-460`, `LoopCore/Managers/LoopCycle.swift:503-526`).
- L7 has no `_id`, so pinned Nightscout inserts a new profile document each time (`v1-profile-023`). Loop skips
  the upload when nothing but `startDate`/`mills` changed (`NSV:382-394`, `NSV:411-419`). Storage round-trip of
  L7, including `carbs_hr`/`delay` as `"0"` and `mills` as a string, is covered; HTTP POST remains the route issue.
- Remote commands depend on L7: without `loopSettings.deviceToken` and `bundleIdentifier` in the newest
  profile, pinned Nightscout can't push commands to Loop (`lib/server/loop.js:31-45`).

## Fields read (L8)

`GET /api/v1/profile/current` must return **one object** (`v1-profile-003`). Loop requires `startDate` (ISO),
`units`, `enteredBy`, `defaultProfile`, `store`, `loopSettings` and **`_id`**. Each profile in `store` needs
`timezone` (must be in Loop's time-zone map), `dia`, `sens`, `carbratio`, `basal`, `target_low`, `target_high`,
and each schedule item needs `timeAsSeconds` and `value` (`NKM/ProfileSet.swift:45-55`, `:97-120`, `:175-199`).
A profile uploaded by another app (no `loopSettings`) can't be parsed, and the import fails with "invalid
response" (`NK:174-177`).

## Scheduling

- Uploads are event driven: new glucose, a finished loop cycle, a carb entry or a settings change each trigger
  an upload of that data type (`RDSM:256-300`; triggers e.g. `Loop/Managers/DeviceDataManager.swift:1241`,
  `:1248`, `Loop/Managers/SettingsManager.swift:424`). In practice there's one round per CGM reading
  (typically every 5 min).
- Data is read from local stores in batches through query anchors. Batch limits: 1000 for glucose, carbs, doses
  and pump events, 50 for dosing decisions, 400 for settings, 100 for workouts (`NSV:199-375`, `NSV:442`). When a
  batch changed the anchor, the next batch follows right away (`RDSM:509`, `RDSM:526-528`).
- No fixed timer and no polling.

## Error handling

- A failed upload marks that data type as failed. Every later trigger, for any type, also re-runs the failed
  types (`RDSM:118-136`, `RDSM:271`). The query anchor only moves after success (`RDSM:505-514`), so nothing
  is lost.
- L6 (devicestatus) errors are swallowed: the batch counts as done even when the POST fails (`NSV:311-321`).
- Override and workout uploads stop if their delete (L5) fails (`NSV:176-179`, `NSV:458-461`).
- Non-200 answers keep the status code and body in the error (`NK:545-548`, `NK:620-622`).

## What t1scout must provide for Loop

- v1 writes: `POST /api/v1/entries`, `/treatments`, `/devicestatus` and `/profile` with **array** bodies,
  answering **200** with an array of the same length that includes `_id`s. `PUT /api/v1/treatments` (single
  object, 24-hex `_id`). `DELETE /api/v1/treatments/{id}` with a 24-hex id **or a UUID** (matched against
  `identifier`), answering 200 when nothing matched too.
- v1 reads: `GET /api/v1/profile/current` (one object), `GET /api/v1/experiments/test` (200 with valid
  credentials, **401** without).
- `api-secret` SHA-1 auth, including the SHA-1 of an access token.
- Serving at the host root: Loop ignores any sub-path in the site URL.
- Profiles stored with `loopSettings` intact, because remote commands depend on it.

## Unknowns

| ID | Question | Why it matters |
|---|---|---|
| U-loop-1 | Which NightscoutService/NightscoutKit commits does the current LoopWorkspace release pin? This survey read the plugin branch heads. | Released Loop builds may behave like an older commit. |
| U-loop-2 | With `UUID_HANDLING` off, what does pinned Nightscout store for an override posted with a UUID `_id`, and can `DELETE /treatments/<uuid>` remove it? | Decides whether t1scout can treat UUID handling as always on. |
| U-loop-3 | Does pinned Nightscout answer `GET /api/v1/experiments/test` with **401** (not 403) for a wrong `api-secret`? Loop shows "unauthorized" only for 401. **Settled: 401** with the v1 body (case `auth-v1-020-bad-secret`). | Affects the setup screen message. |
| U-loop-4 | Is the plain insert on every changed profile (L7, no `_id`) a problem for `/profile/current` ordering when two profiles share a `startDate`? | Remote commands and the L8 import read the newest profile. |
| U-loop-5 | Does any Loop setup send a sub-path URL (Nightscout behind a reverse-proxy path)? Loop drops the path, so such setups can't work today. | Confirms that t1scout doesn't need sub-path support for Loop. |
