# Client survey: Trio

How Trio talks to Nightscout: what it sends, what it reads, how it authenticates and how it reacts to errors.
Summary and comparison with other clients: [README.md](README.md).

## Source

| | |
|---|---|
| Repository | `nightscout/Trio` (branch `main`, the default) |
| Commit | `0b29cd53415e7f0e668677749cad8daf81c68c2f` (`0b29cd5`, committed 2026-10-07) |
| Read on | 2026-12-12 |

Citations are `path:line` in that commit, with these abbreviations:

| Short | Path |
|---|---|
| `API` | `Trio/Sources/Services/Network/Nightscout/NightscoutAPI.swift` (every HTTP request) |
| `MGR` | `Trio/Sources/Services/Network/Nightscout/NightscoutManager.swift` (what is uploaded and when) |
| `M/` | `Trio/Sources/Models/` |

Trio is an **uploader** that also **reads** carbs, temporary targets and (optionally) glucose back from
Nightscout. It uses **API v1 only**, with the `api-secret` header. No socket.io, API v2 or API v3 use was found
(a search for `socket`, `api/v2`, `api/v3`, `Authorization` and `token=` over `Trio/Sources` only finds
unrelated Tidepool, APNs and system code).

Out of scope:

- Trio's own **remote control** arrives as Apple push notifications sent by follower apps, not through
  Nightscout (`Trio/Sources/Services/RemoteControl/`). It touches Nightscout only by uploading the profile (T9)
  and a note (T5).
- The "local glucose source" reads a Nightscout-like server on `http://127.0.0.1:<port>` run by another app on
  the phone (`MGR:346-366`). That is the same request as T1 against a different server.

## Configuration and base URL

- Settings: URL and API secret, both stored in the keychain. Without **both**, no request is made
  (`MGR:91-99`). The secret may be empty: `NightscoutAPI` then sends no auth header (`API:8-11`).
- Request URLs keep only **scheme, host and port**. Any sub-path is dropped (for example `API:69-73`,
  `API:118-122`, `API:299-303`). The exception is the connection check (T5 with no secret), which appends the
  path to the full URL (`API:52`).
- Switches: upload on/off, download on/off, upload glucose on/off (`MGR:79-89`). Reads of carbs and temp targets
  need "download". The glucose read (T1) runs only when Nightscout is chosen as the CGM source (`MGR:355-385`,
  `Trio/Sources/APS/FetchGlucoseManager.swift:273-274`).

## Authentication

- `api-secret: <SHA-1 hex of the entered secret>` on every request when a secret is set (lower-case hex,
  `API:559-569`; header e.g. `API:90-92`). No `token` query parameter or `Authorization` header is sent.
- As for Loop, pinned Nightscout also accepts the SHA-1 of an **access token** in `api-secret`
  (`lib/authorization/index.js:201-205`, `lib/authorization/storage.js:290`, `:386`), so a token typed into the
  secret field works.

## Endpoints

Paths are exactly as Trio sends them, including the `.json` suffix on writes and deletes.

| # | Method | Path | Query | Body | Success | When | Source |
|---|---|---|---|---|---|---|---|
| T1 | GET | `/api/v1/entries/sgv.json` | `count=1600`, `find[dateString][$gte]=<ISO>` | none | any (status not checked) | every 1 min, only with Nightscout as CGM source | `API:68-106`, `Trio/Sources/APS/FetchGlucoseManager.swift:58`, `:98-135` |
| T2 | GET | `/api/v1/treatments.json` | `find[carbs][$exists]=true`, `find[$and][<i>][enteredBy][$ne]=<name>` ×5, `find[created_at][$gt]=<ISO now − 1 day>` | none | 2xx | every 1 min when download is on | `API:108-158`, `Trio/Sources/APS/FetchTreatmentsManager.swift:16`, `:24-35`, `MGR:409-422` |
| T3 | GET | `/api/v1/treatments.json` | `find[eventType]=Temporary+Target`, `find[duration][$exists]=true`, the same `$ne` list, `find[created_at][$gt]=<ISO now − 1 day>` | none | 2xx | every 1 min when download is on | `API:253-296`, `MGR:424-437` |
| T4 | POST | `/api/v1/entries.json` | none | JSON **array**, ≤ 100 per request | 2xx | new glucose readings, when glucose upload is on | `API:338-371`, `MGR:966-984` |
| T5 | POST | `/api/v1/treatments.json` | none | JSON **array**, ≤ 100 per request | 2xx | new carbs, fat/protein units, pump history, temp targets, overrides, notes, and the connection check | `API:298-336`, `API:477-510`, `MGR:1011-1040`, `MGR:1096-1110`, `MGR:1139-1170`, `MGR:1258-1315` |
| T6 | POST | `/api/v1/devicestatus.json` | none | **one object** | 2xx | after each algorithm run with a new determination | `API:373-405`, `MGR:535-715` |
| T7 | DELETE | `/api/v1/treatments.json` | `find[id][$eq]=<id>` | none | 2xx | the user deletes a carb or insulin entry in History | `API:160-186`, `API:224-251`, `Trio/Sources/Modules/History/HistoryProvider.swift:20`, `:27` |
| T8 | DELETE | `/api/v1/entries.json` | `find[$or][0][id][$eq]=<id>`, `find[$or][1][dateString][$eq]=<ISO>` | none | 2xx | the user deletes a glucose reading in History | `API:188-222`, `Trio/Sources/Modules/History/HistoryProvider.swift:41` |
| T9 | POST | `/api/v1/profile.json` | none | **one profile-set object** | **exactly 200** | after any therapy-setting edit, and on remote-control profile changes | `API:407-441`, `MGR:741-870`; callers e.g. `Trio/Sources/Modules/BasalProfileEditor/BasalProfileEditorStateModel.swift:126`, `Trio/Sources/Services/RemoteControl/TrioRemoteControl+APNS.swift:24` |
| T10 | DELETE | `/api/v1/treatments.json` | `find[created_at][$eq]=<ISO>`, `find[eventType][$eq]=Exercise` | none | 2xx | before re-posting an override whose duration changed | `API:445-475`, `MGR:1200-1223` |
| T11 | GET | `/api/v1/profile.json` | `count=1` | none | 2xx **and** `Content-Type: application/json` | onboarding: import settings from Nightscout | `API:512-556`, `Trio/Sources/Modules/Onboarding/OnboardingStateModel+Nightscout.swift:61` |
| T5′ | POST / GET | `/api/v1/treatments.json` | none | with a secret: a `Note` treatment `{"eventType":"Note","enteredBy":"Trio","notes":"Trio connected"}`; without: plain GET | 2xx (`Trio/Sources/Services/Network/NetworkService.swift:20-23`) | "connect" in setup and settings | `API:45-66`, `Trio/Sources/Modules/NightscoutConfig/NightscoutConfigProvider.swift:13`, `Trio/Sources/Modules/Onboarding/OnboardingStateModel+Nightscout.swift:24` |

Notes on specific calls:

- **The connection check writes data.** With a secret, T5′ posts a real `Note` treatment every time the user
  checks the connection (`API:45-58`).
- **T2/T3 exclude other uploaders' records** with `find[$and][i][enteredBy][$ne]` for `Trio`, `AndroidAPS`,
  `openaps://AndroidAPS`, `iAPS` and `loop://iPhone` (`API:23-29`, `API:108-115`). Pinned Nightscout allows `$and`
  at the top level and `$ne` on fields (`v1-query-041`). `$exists` operands are read as booleans
  (`v1-query-046`).
- **T3 sends `Temporary+Target`** with a literal `+` (`API:261`). It only matches because the server decodes `+`
  in a query string as a space (U-trio-3).
- **T7 deletes by Trio's own `id` field**, not by `_id`. Without a date constraint pinned Nightscout limits a
  `find` delete to `created_at` within the last **4 days** (`v1-treatments-051`, `v1-query-060`), so older
  entries aren't deleted on the server.
- **T8 combines `$or` with `dateString`.** It's unknown whether the 4-day window is added when `dateString`
  only appears inside `$or` (U-trio-1).
- **T10 then T5** replaces an override: the old entry is deleted by `created_at` + `eventType`, then re-posted,
  because Nightscout's chart only redraws a changed duration for a new record (`API:443-444`, `MGR:1212-1216`).
- **T11** needs the response's MIME type to be exactly `application/json` (`API:537-539`), and reads
  `store["default"]` of the first profile only (`API:542-549`). A profile set without a profile named `default`
  fails the import.

## Fields written

Dates are encoded as ISO-8601 UTC **with milliseconds** (`2026-01-15T08:00:00.000Z`)
(`Trio/Sources/Helpers/JSON.swift:87`, `Trio/Sources/Helpers/Formatters.swift:19-23`, `:127-132`).

| Call | Fields | Source |
|---|---|---|
| T4 | `_id`, `id`, `sgv`, `mbg`, `direction`, `date`, `dateString`, `unfiltered`, `filtered`, `noise`, `glucose`, `type`, `activationDate`, `sessionStartDate`, `transmitterID` (whichever are set) | `M/BloodGlucose.swift:60-76` |
| T5 treatments | `duration`, `raw_duration`, `raw_rate`, `absolute`, `rate`, `eventType`, `created_at`, `enteredBy` (`Trio`), `bolus`, `insulin`, `notes`, `carbs`, `fat`, `protein`, `foodType`, `targetTop`, `targetBottom`, `glucoseType`, `glucose` (string), `units`, `id` (Trio's own id), `fpuID` | `M/NightscoutTreatment.swift:4-25`, `:42-63`, `:27` |
| T5 event types | `Bolus`, `SMB`, `External Insulin`, `Meal Bolus`, `Correction Bolus`, `Snack Bolus`, `BolusWizard`, `TempBasal`, `TempBasalDuration`, `PumpSuspend`, `PumpResume`, `PumpAlarm`, `PumpBattery`, `Rewind`, `Prime`, `JournalEntryMealMarker`, `SiteChange`, `Note`, `Temp Basal`, `Carb Correction`, `Temporary Target`, `Insulin Change`, `Site Change`, `Pump Battery Change`, `Announcement`, `Sensor Start`, `Exercise`, `BG Check` | `Model/Helper/PumpEvent+helper.swift:45-73` |
| T5 overrides | `duration`, `eventType: "Exercise"`, `created_at`, `enteredBy`, `notes`. **No client id**: the model's `id` isn't encoded | `M/NightscoutExercise.swift:3-30`, `Model/Helper/OverrideStored+helper.swift:34-36` |
| T6 | `device: "Trio"`, `openaps` (`iob`, `suggested`, `enacted` (oref determinations), `version`, `recommendedBolus`, `dosingMode`), `pump` (`clock`, `battery`, `reservoir`, `status`, `bolusIncrement`), `uploader` (`batteryVoltage`, `battery` (integer percent), `isCharging`). No `created_at`. | `M/NightscoutStatus.swift:3-32`, `MGR:680-690` |
| T9 | `defaultProfile: "default"`, `startDate` (ISO), `mills`, `units`, `enteredBy: "Trio"`, `store` (`default`: `dia`, `carbs_hr`, `delay`, `timezone`, `target_low`, `target_high`, `sens`, `basal`, `carbratio` as `{time, value, timeAsSeconds}` lists, `units`), `bundleIdentifier`, `deviceToken`, `isAPNSProduction`, `overridePresets` (`name`, `duration`, `percentage`, `target`), `teamID`, `expirationDate`. No `_id`. | `M/NightscoutStatus.swift:34-73`, `MGR:833-858` |

Notes:

- T6 has no `created_at`, so pinned Nightscout sets it to the time it receives the status (`v1-devicestatus-022`).
- T9 has no `_id`, so every upload inserts a new profile document (`v1-profile-023`). Storage round-trip of T9,
  including Trio extra keys and numeric `carbs_hr`/`delay`, is covered; HTTP POST remains the route issue.
- Re-uploads of treatments with the same `id` replace the stored one, matched by `created_at` + `eventType` +
  `id` (`v1-treatments-027`, rule 3). Overrides carry no id and fall back to rule 4 (`created_at` + `eventType`
  + same `carbs`/`insulin`).

## Fields read

| Call | Fields | Source |
|---|---|---|
| T1 | `_id`, `id`, `sgv` (int or double), `mbg`, `direction`, **`dateString` (required, must parse as ISO-8601)**, `date` (falls back to `dateString`), `unfiltered`, `filtered`, `noise`, `type`, … | `M/BloodGlucose.swift:60-115` |
| T2 | `_id`, `created_at`, `actualDate`, `carbs`, `fat`, `protein`, `notes`, `enteredBy`, `isFPU`, `fpuID` | `M/CarbsEntry.swift:28-38` |
| T3 | `_id`, `name`, `created_at`, `targetTop`, `targetBottom`, … | `M/TempTarget.swift:49-54` |
| T11 | `store.default`: `dia`, `carbs_hr`, `delay`, `timezone`, `target_low`, `target_high`, `sens`, `basal`, `carbratio`, `units` | `M/NightscoutStatus.swift:40-51`, `API:542-549` |

Dates are decoded with or without milliseconds, and nothing else (`Trio/Sources/Helpers/Formatters.swift:116-124`).
**One undecodable record fails the whole response.** T1 then returns no readings (`API:94-105`), and T2/T3
log an error and store nothing (`API:146-157`, `MGR:415-421`). Pinned Nightscout stores `dateString` in UTC `Z`
form on POST (`v1-entries-007`), but with `DE_NORMALIZE_DATES` on it answers with an offset (`v1-entries-012`),
which must still parse (U-trio-2).

## Scheduling

- **Uploads** are event driven. For each data type, a Core Data fetched-results controller watches "not yet
  uploaded" records and requests an upload when it changes. Requests are coalesced, and runs of one type never
  overlap (`MGR:44-58`, `MGR:109-120`, `Trio/Sources/Services/Network/Nightscout/NightscoutUploadSerializer.swift`).
  A record is marked uploaded only after success (for example `MGR:973-978`).
- **Reads**: T2 and T3 every **1 min** (`Trio/Sources/APS/FetchTreatmentsManager.swift:16`). T1 every **1 min**
  when Nightscout is the CGM source (`Trio/Sources/APS/FetchGlucoseManager.swift:58`), from the newest local
  reading of the last day (`Trio/Sources/APS/Storage/GlucoseStorage.swift:365-391`). T2/T3 look back 1 day
  (`Trio/Sources/APS/Storage/CarbsStorage.swift:352-354`, `Trio/Sources/APS/Storage/TempTargetsStorage.swift:272-274`).
- Request timeout: 60 s (`API:20`).

## Error handling

- Failed uploads leave records unmarked, so they are retried on the next trigger (for example `MGR:966-984`).
- T6 failures are logged only (`MGR:712-714`). The determination stays "not uploaded" and goes with the next
  status.
- T1 failures (including decode errors) give an empty result, not an error (`API:102-105`).
- T9 treats anything but **200** as failure (`API:438-440`). Pinned Nightscout answers 200 (`v1-profile-024`).

## What t1scout must provide for Trio

- v1 writes with the `.json` suffix on the path: `POST /api/v1/entries.json`, `/treatments.json`,
  `/devicestatus.json` (single object), `/profile.json` (single object, answers **200**).
- v1 deletes **by query**: `DELETE /api/v1/treatments.json?find[...]` (by `id`, or by `created_at` + `eventType`)
  and `DELETE /api/v1/entries.json?find[$or][...]`, with the same 4-day default window as Nightscout.
- v1 reads: `GET /api/v1/entries/sgv.json` with `find[dateString][$gte]` and `count=1600`; `GET
  /api/v1/treatments.json` with `$exists`, top-level `$and` of `$ne`, `$gt` on `created_at`, and `+`-encoded
  spaces; `GET /api/v1/profile.json?count=1` answering with `Content-Type: application/json`.
- `api-secret` SHA-1 auth, including the SHA-1 of an access token.
- Serving at the host root: Trio drops any sub-path.

## Unknowns

| ID | Question | Why it matters |
|---|---|---|
| U-trio-1 | For `DELETE /api/v1/entries.json?find[$or][0][id][$eq]=…&find[$or][1][dateString][$eq]=…` (T8), does pinned Nightscout add the 4-day `date` window (`v1-query-060`), or does `dateString` inside `$or` suppress it? | Decides which readings T8 can delete. |
| U-trio-2 | With `DE_NORMALIZE_DATES` on, does every `dateString` returned by T1 still parse in Trio (ISO-8601 with offset, with or without milliseconds)? | One unparsable record empties the whole T1 result. |
| U-trio-3 | Does pinned Nightscout decode `find[eventType]=Temporary+Target` (literal `+`) as `Temporary Target`? Expected yes (standard query decoding); confirm with a case. | T3 returns nothing if `+` is kept. |
| U-trio-4 | Do `find[$and][i][enteredBy][$ne]` lists with a numeric index survive query parsing as an array (not an object with keys `"0"`…`"4"`)? | If not, T2/T3 might be refused with 400 or ignore the filter. |
| U-trio-5 | Is the `main` branch what users build? Trio development happens on other branches; this survey read the default branch. | Behaviour may differ in newer builds. |
