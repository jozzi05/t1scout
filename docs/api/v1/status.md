# API v1: status

`/api/v1/status` tells clients the server version, units, thresholds, enabled features and whether the API
accepts writes. Most follower apps call it first. Shared rules are in [query.md](query.md).

Citations: `path:line` at Nightscout **v15.0.9** (`c6a0d8e`). Router: `lib/api/status.js` (below: `api/status`).

## Endpoint

| Method | Path | Permission | Source |
|---|---|---|---|
| GET | `/api/v1/status` with suffix `.json` `.html` `.txt` `.js` `.svg` `.png` | `api:status:read` | `api/status:14-62` |

Auth details: [auth.md](../auth.md).

## Formats

| ID | Behaviour | Source |
|---|---|---|
| v1-status-001 | Negotiation order is `html, png, svg, js, text, json`, so **`/status` with `Accept: */*` or no `Accept` answers HTML** `<h1>STATUS OK</h1>`. Clients must use `.json` or `Accept: application/json`. | `api/status:40-61` |
| v1-status-002 | `.json` → the JSON document below. | `api/status:58-60` |
| v1-status-003 | `.txt` → `STATUS OK` (`text/plain`). | `api/status:55-57` |
| v1-status-004 | `.js` → `this.serverSettings = <json> ;` (the JSON document, as a script). | `api/status:10-12,50-54` |
| v1-status-005 | `.png` / `.svg` → **302** redirect to a third-party badge URL (`img.shields.io`). | `api/status:39,44-49` |
| v1-status-006 | An `Accept` no format matches (`application/xml`, `text/javascript`, or `.csv` / `.tsv`, which the v1 suffix rewrite turns into `text/csv` / `text/tab-separated-values`) → **406** `text/plain; charset=utf-8` `406 Not Acceptable\n`. Every 200 and 406 sends `Vary: Accept`. An empty `Accept` answers HTML, like a missing one. | `lib/server/error-handler.js`, `api/status:40-61` |
| v1-status-007 | Without `api:status:read` (no credential and default roles `denied`, or a token without it) → the v1 **401** (auth-v1-005), before any format is chosen. | `api/status:14`, [auth.md](../auth.md) |

`.js` is a suffix only on the status router: it has its own list (`json svg csv txt png html js`,
`api/status:10-12`), while the v1 list has no `js` (`lib/api/index.js:42-44`), so `/api/v1/entries.js` is 404.
`mime` 2.6.0 maps `js` to `application/javascript` (settles U-status-1). Upper-case suffixes (`.JSON`) are 404.

## JSON document

| ID | Field | Type / value | Source |
|---|---|---|---|
| v1-status-010 | `status` | `"ok"` | `api/status:25` |
| v1-status-011 | `name` | `"nightscout"` (package name) | `api/status:26`, `lib/server/env.js:150` |
| v1-status-012 | `version` | package version string, `"15.0.9"` | `api/status:27`, `lib/server/env.js:149` |
| v1-status-013 | `serverTime` | ISO-8601 UTC string with ms; `serverTimeEpoch`: number (ms) of the same instant | `api/status:24,28-29` |
| v1-status-014 | `apiEnabled` | boolean: an API secret is configured | `api/status:30`, `lib/api/index.js:17-24` |
| v1-status-015 | `careportalEnabled`, `boluscalcEnabled` | boolean: `apiEnabled` and the feature is in `settings.enable` | `api/status:31-32` |
| v1-status-016 | `settings` | object, see below | `api/status:20,33` |
| v1-status-017 | `extendedSettings` | object keyed by plugin name (client-default plugins and `devicestatus`); keys with no settings are absent | `api/status:19,34`, `lib/plugins/index.js:341-351` |
| v1-status-018 | `authorized` | `null` unless a valid access token is passed as `?token=` (or `?secret=`); then `{token (JWT), sub, permissionGroups, iat, exp}` | `api/status:22,35`, `lib/authorization/index.js:306-331` |
| v1-status-019 | `runtimeState` | `"booting"`, `"loaded"` or `"booted"` | `api/status:36`, `lib/server/bootevent.js:51,384,448` |

## `settings`

The settings object is a deep copy of the server settings with secret keys removed (`apnsKey apnsKeyId
developerTeamId userName password obscured obscureDeviceProvenance`, at any depth), and with features named in
`obscured` removed from `enable` (`lib/settings.js:77-85,117-142`).

| ID | Behaviour | Source |
|---|---|---|
| v1-status-030 | Keys and defaults: `units "mg/dl"`, `timeFormat 12`, `dayStart 7`, `dayEnd 21`, `nightMode false`, `editMode true`, `showRawbg "never"`, `customTitle "Nightscout"`, `theme "default"`, `alarmUrgentHigh/High/Low/UrgentLow true`, `alarmUrgentHighMins [30,60,90,120]`, `alarmHighMins [30,60,90,120]`, `alarmLowMins [15,30,45,60]`, `alarmUrgentLowMins [15,30,45]`, `alarmUrgentMins [30,60,90,120]`, `alarmWarnMins [30,60,90,120]`, `alarmTimeagoWarn true`, `alarmTimeagoWarnMins 15`, `alarmTimeagoUrgent true`, `alarmTimeagoUrgentMins 30`, `alarmPumpBatteryLow false`, `language "en"`, `scaleY "log"`, `showPlugins`, `showForecast "ar2"`, `focusHours 3`, `heartbeat 60`, `baseURL ""`, `authDefaultRoles "readable"`, `thresholds {bgHigh 260, bgTargetTop 180, bgTargetBottom 80, bgLow 55}`, `insecureUseHttp false`, `secureHstsHeader true`, `secureHstsHeaderIncludeSubdomains false`, `secureHstsHeaderPreload false`, `secureCsp false`, `deNormalizeDates false`, `showClockDelta false`, `showClockLastTime false`, `frameUrl1..8 ""`, `frameName1..8 ""`, `authFailDelay 5000`, `adminNotifiesEnabled true`, `authenticationPromptOnLoad false`. | `lib/settings.js:7-75` |
| v1-status-031 | Computed keys also present: `enable` (array of feature names), `alarmTypes` (`["predict"]` or `["simple"]`), `DEFAULT_FEATURES` (array; an acknowledged leak, see the TODO). | `lib/settings.js:182,226-281` |
| v1-status-032 | `units` is passed through as configured (`"mg/dl"`, `"mmol"`, …); clients must not assume one spelling. | `lib/settings.js:8,205-216` |
| v1-status-033 | `thresholds` are numbers **in mg/dL even on an mmol site**: values below 30 are taken as mmol/L and converted (`× 18.01559`, rounded). | `lib/settings.js:286-303`, `lib/constants.json:10` |
| v1-status-034 | Thresholds are forced into order `bgLow < bgTargetBottom < bgTargetTop < bgHigh` by moving the offending value by 1. | `lib/settings.js:309-332` |
| v1-status-035 | `showPlugins` is a space-separated string; `" delta direction upbat"` is always appended (and `rawbg` when `showRawbg` is `always`/`noise`). | `lib/settings.js:334-350` |
| v1-status-036 | `timeFormat`, threshold values and `authFailDelay` are numbers; alarm `*Mins` are arrays of numbers; boolean-ish settings from the environment (`on`/`true`/`off`/`false`) become booleans. | `lib/settings.js:87-115,144-180` |

## Example (generated data)

```http
GET /api/v1/status.json
```

```json
{"status":"ok","name":"nightscout","version":"15.0.9","serverTime":"2026-01-15T08:00:00.000Z",
 "serverTimeEpoch":1768464000000,"apiEnabled":true,"careportalEnabled":true,"boluscalcEnabled":false,
 "settings":{"units":"mmol","timeFormat":24,"customTitle":"Synthetic Site","theme":"colors","language":"en",
   "thresholds":{"bgHigh":252,"bgTargetTop":180,"bgTargetBottom":72,"bgLow":54},
   "alarmTypes":["predict"],"enable":["careportal","iob","cob","bgnow","delta","direction","timeago","ar2"],
   "showPlugins":"dbsize delta direction upbat", "...":"(remaining keys as in v1-status-030)"},
 "extendedSettings":{"devicestatus":{"advanced":true}},"authorized":null,"runtimeState":"loaded"}
```

## t1scout

Behind the `v1.status` legacy flag ([legacy-flags.md](../legacy-flags.md)), with permission `status:read`.
Known differences: [ADR 0006](../../adr/0006-storage-schema.md) KD-94 (JSON and JS answer 503 while the site's
units are not set), KD-95 (badges answer 406, never a third-party redirect) and KD-96 (what the document reports).

| Field | t1scout reports |
|---|---|
| `status`, `name`, `version`, `runtimeState` | `"ok"`, `"nightscout"`, `"15.0.9"`, `"loaded"` |
| `serverTime`, `serverTimeEpoch` | one reading of the server clock |
| `apiEnabled` | a legacy flag that accepts v1 writes is served |
| `careportalEnabled`, `boluscalcEnabled` | `apiEnabled` and treatment creates served (`v1.treatments.write`); `false` |
| `settings.units`, `thresholds`, `customTitle` | the site settings: `"mg/dl"` or `"mmol"`; mg/dL numbers; the site name or `"Nightscout"` |
| `settings.authDefaultRoles` | `"readable"` with public read on, else `"denied"` |
| `settings.enable` | `cors`, Nightscout's default features and `ar2` (`careportal` only when a served flag creates treatments: `v1.treatments.write`) |
| other `settings` keys, `extendedSettings` | Nightscout's defaults |
| `authorized` | always `null` |

## Unknowns

- U-status-1 (settled): `.js` answers `application/javascript; charset=utf-8` (pinned `mime` 2.6.0).
- U-status-2 (settled for the default plugin set): `extendedSettings` is `{"devicestatus":{"advanced":true,"days":1}}`
  (recorded `v1-status-002`). Other plugins enabled through `ENABLE` may add keys.
- U-status-3: Whether `settings` can contain further keys set only through the database-backed settings
  (`settings` collection) was not traced.
