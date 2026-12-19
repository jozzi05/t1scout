# Nightscout plugins and computations

Inventory of what Nightscout 15.0.9 computes and displays. Source is
`nightscout/cgm-remote-monitor` at `c6a0d8ed65637bc90d3090e6e7a0f752041c57fd`
(`package.json` version `15.0.9`). The tree was read only. It was not built or run.
Paths are `path:line` in that tree. Glucose is stored as mg/dL (`mgdl`). Display
conversion uses `MMOL_TO_MGDL` = 18.01559 (`lib/constants.json:10`). mmol/L is used
only when display units are `mmol`.

Recommendations are for t1scout: one person, privacy first, both glucose units.
**Keep** means match the behaviour. **Redesign** means keep the job, change the
method. **Drop** means do not build it.

## How plugins turn on

`ENABLE` is a space-separated list. `DISABLE` removes names from it
(`lib/settings.js:226-280`). These names are on unless disabled
(`lib/settings.js:182`):

`bgnow delta direction timeago devicestatus upbat errorcodes profile bolus dbsize runtimestate basal careportal`

`pushover` is also turned on when `PUSHOVER_API_TOKEN` is set (`lib/settings.js:264`).
`treatmentnotify` is turned on when `careportal`, `pushover`, or `maker` is on
(`lib/settings.js:266`).

`ALARM_TYPES` is `predict`, `simple`, or both. If unset: `simple` when any `BG_*`
env was set, otherwise `predict` (`lib/settings.js:244-253`). `predict` enables
`ar2`. `simple` enables `simplealarms` (`lib/settings.js:272-273`).

A plugin runs only when its registered name is in `enable`
(`lib/plugins/index.js:223-232`). File names that are not the registered name:
`boluswizardpreview` → `bwp`, `cannulaage` → `cage`, `sensorage` → `sage`,
`insulinage` → `iage`, `batteryage` → `bage`, `basalprofile` → `basal`
(`lib/plugins/index.js:135-142`).

`SHOW_PLUGINS` chooses which enabled plugins draw a pill. These draw whenever
enabled, even if absent from that list (`lib/plugins/index.js:257-261`):
`ar2 bgnow delta direction timeago upbat rawbg errorcodes profile bolus`.
The default `showPlugins` string is `dbsize` (`lib/settings.js:33`), then the code
appends ` delta direction upbat` (`lib/settings.js:337`). Every enabled name is
added only when that string is empty (`lib/settings.js:334-348`). The README says
the default is all enabled plugins (`README.md:325`). An unset value does not take
that path. `SHOW_FORECAST` defaults to `ar2` (`lib/settings.js:35`).

Extended settings are `PLUGIN_SNAKE_CASE`, seen by that plugin as camelCase
(`README.md:779-784`). Alarm levels: urgent 2, warn 1, info 0
(`lib/constants.json:19-21`). One notifier per group is sent; a higher snooze
covers a lower level. Default silence is 30 minutes (`lib/notifications.js:1`,
`lib/notifications.js:80-158`, `lib/notifications.js:174`).

## Summary

| Feature | What | Recommendation |
|---|---|---|
| BG now | Latest SGV and colour vs thresholds | Keep |
| Delta | Change over the last ~5 minutes | Keep |
| Direction | Trend arrow from the entry | Keep |
| Time ago | Age of the last SGV; stale alarm | Keep |
| Uploader battery | Phone battery from device status | Keep |
| Raw BG | Dexcom calibration applied to raw counts | Redesign |
| AR2 forecast | Log-glucose AR(2) cone and alarm | Drop |
| Simple alarms | Compare current BG to four thresholds | Keep |
| IOB | Insulin still active | Redesign |
| COB | Carbs still absorbing | Redesign |
| Bolus wizard preview | Correction units from BG, IOB, profile | Redesign |
| Basal profile | Scheduled basal plus temp and combo | Keep |
| CAGE / SAGE / IAGE / BAGE | Hours since a treatment | Keep |
| Loop pill | Loop device status and forecast | Keep |
| OpenAPS pill | OpenAPS, AndroidAPS, and Trio status | Keep |
| Override pill | Active Loop override | Keep |
| Pump pill | Reservoir, battery, clock | Keep |
| xDrip-js pill | Transmitter state from device status | Keep |
| Care Portal | Form that writes treatments | Keep |
| Treatment notify | Notify and snooze after a treatment | Redesign |
| Speech | Browser speech of BG, delta, IOB | Keep |
| Error codes | Dexcom `sgv` error numbers | Keep |
| Database size | Mongo logical size vs a quota | Drop |
| Webhook | POST latest mg/dL to a URL | Redesign |
| Pushover | Push alarms to pushover.net | Drop |
| IFTTT Maker | POST alarms to IFTTT | Drop |
| Alexa / Google Home | Voice assistants | Drop |
| Bridge / MiniMed / Connect | Pull from vendor clouds | Drop |
| Food | Local food list for the bolus form | Redesign |
| CORS | Allow other sites to call the API | Redesign |
| Reports | Charts and statistics over SGV history | Redesign |
| Profile and bolus settings | How insulin and profiles are drawn | Keep |

## BG now

Shows the newest sensor glucose and colours it against the four thresholds.
Inputs: `entries` with `sgv` / `mgdl`, `mills`, `device`. Readings are grouped into
5-minute buckets (4 buckets). The bucket mean is the sum of non-error `mgdl`
values divided by the count. An error is a missing `mgdl` or `mgdl` < 39
(`lib/plugins/bgnow.js:57-140`). On by default. No plugin-specific env vars.

**Keep.** This is the main number. Store a canonical glucose and format both units
at the edge. Do not treat 39 as a magic error in mmol/L.

## Delta

Shows the change between the newest bucket mean and the previous one.
`absolute` = recent mean − previous mean. `elapsedMins` is the gap.
If the gap is over 9 minutes, `mean5MinsAgo` is interpolated to a 5-minute change;
otherwise it is the previous mean. Displayed delta is `round(recent − mean5MinsAgo)`.
In mmol mode the two means are converted before subtraction
(`lib/plugins/bgnow.js:142-173`). The `delta` plugin object lives in `bgnow.js`
(`lib/plugins/bgnow.js:245`). `lib/data/calcdelta.js` is a different thing: it diffs
database snapshots for the live update, not blood glucose.

**Keep.** Always compute the displayed delta in the active unit. Say when the
5-minute value was interpolated.

## Direction

Shows an arrow for `direction` on the latest SGV, only if that SGV is current
(`lib/plugins/direction.js:13-20`). Names are normalised (`up` → `SingleUp`,
`slideup` → `FortyFiveUp`, and the same for down) (`lib/direction-normalizer.js:3-31`).
Arrows: TripleUp ⤊, DoubleUp ⇈, SingleUp ↑, FortyFiveUp ↗, Flat →, FortyFiveDown ↘,
SingleDown ↓, DoubleDown ⇊, TripleDown ⤋, not computable `-`, rate out of range ⇕
(`lib/plugins/direction.js:55-75`). If `mgdl` < 39 the label becomes an error mark
(`lib/plugins/direction.js:31-33`).

**Keep.** Display the uploader's arrow. Do not invent one from delta unless a later
ticket says so.

## Time ago

Shows how long since the last SGV: minutes, hours, days, or "long ago"
(`lib/plugins/timeago.js:155-159`). A future reading within 5 minutes is shown as
1 minute ago (`lib/plugins/timeago.js:124-140`).

Stale alarms (only if `TIMEAGO_ENABLE_ALERTS` is true): warn at
`ALARM_TIMEAGO_WARN_MINS` (default 15, alarm on), urgent at
`ALARM_TIMEAGO_URGENT_MINS` (default 30, alarm on)
(`lib/settings.js:27-30`, `lib/plugins/timeago.js:91-108`). The browser skips the
alarm for about 10 seconds after a long sleep (`lib/plugins/timeago.js:72-88`).

**Keep.** Stale data is a safety signal. Thresholds in minutes, not in glucose units.

## Uploader battery

Shows the latest uploader battery percent from device status. Warn below
`UPBAT_WARN` (30), urgent below `UPBAT_URGENT` (20). Alerts off unless
`UPBAT_ENABLE_ALERTS` is true (`lib/plugins/upbat.js:16-21`). Tooltip can show
voltage and temperature when those fields exist (`lib/plugins/upbat.js:210-213`).

`devicestatus` is not a plugin file. It is an `ENABLE` name. `DEVICESTATUS_ADVANCED`
defaults to true and sends device-status history to the browser. `DEVICESTATUS_DAYS`
defaults to 1 (`README.md:786-787`).

**Keep** the battery pill for a local uploader. **Drop** shipping the full device
status history to every page view by default.

## Raw BG

Applies the latest calibration to Dexcom raw counts.
`unfiltered`: `scale * (unfiltered − intercept) / slope`.
`filtered`: same with `filtered`.
`unsmoothed` (default): unfiltered raw divided by `(filtered raw / sgv)`, which
amplifies the wiggle (`lib/plugins/rawbg.js:14-73`, `lib/plugins/rawbg.js:133-140`).
Shown when `SHOW_RAWBG` is `always`, or `noise` and noise ≥ 2 or `mgdl` < 40.
`SHOW_RAWBG` defaults to `never` (`lib/settings.js:13`, `lib/plugins/rawbg.js:80-85`).
Noise labels: 0 `---`, 1 Clean, 2 Light, 3 Medium, 4 Heavy (`lib/plugins/rawbg.js:88-101`).
`RAWBG_DISPLAY` selects the algorithm. Not in the default `ENABLE` list.

**Redesign.** Keep it optional for Dexcom raw. Name the three formulas in the UI.
Do not use the `< 40` test as if it were mmol/L.

## AR2 forecast

Forecasts glucose with a two-coefficient autoregression on log glucose.
Constants: `BG_REF` 140, `BG_MIN` 36, `BG_MAX` 400, `AR` = [−0.723, 1.716]
(`lib/plugins/ar2.js:6-11`). State: `prev = ln(mean5MinsAgo / 140)`,
`curr = ln(mean / 140)` (`lib/plugins/ar2.js:264-274`). Each 5-minute step:
`next = −0.723 * prev + 1.716 * curr`, then `mgdl = round(140 * exp(curr))`,
clamped to 36–400 (`lib/plugins/ar2.js:277-310`). Needs a numeric 5-minute mean
and a current mean ≥ 36 (`lib/plugins/ar2.js:252-261`).

The alarm uses six predicted points. `avgLoss` is the mean of
`(log10(predicted / 120))²`. Warn above 0.05, urgent above 0.10
(`lib/plugins/ar2.js:7-8`, `lib/plugins/ar2.js:92-105`, `lib/plugins/ar2.js:194-200`).
The chart cone uses 13 fixed step sizes and `AR2_CONE_FACTOR` (default 2; 0 is one
line) (`lib/plugins/ar2.js:111-139`, `lib/plugins/ar2.js:244-249`). On by default
when `ALARM_TYPES` includes `predict`.

**Drop.** The fit is hard-coded in mg/dL (140 and 120). The loss does not use the
user's thresholds. A closed-loop upload already carries its own forecast.

## Simple alarms and thresholds

If the latest SGV is under 10 minutes old and `mgdl` > 39, compare the scaled value
to thresholds (`lib/plugins/simplealarms.js:21-67`):

| Condition | Level | Sound |
|---|---|---|
| above `BG_HIGH` and urgent-high on | urgent | persistent |
| above `BG_TARGET_TOP` and high on | warn | climb |
| below `BG_LOW` and urgent-low on | urgent | persistent |
| below `BG_TARGET_BOTTOM` and low on | warn | falling |

Defaults, stored as mg/dL: high 260, target top 180, target bottom 80, low 55
(`lib/settings.js:40-45`). On an mmol site, a threshold below 30 is treated as
mmol/L and multiplied by 18.01559; 30 or more is kept as mg/dL
(`lib/settings.js:290-302`). Overlapping thresholds are nudged by 1 mg/dL
(`lib/settings.js:309-331`). Snooze minute lists: urgent high and high `30 60 90 120`,
low `15 30 45 60`, urgent low `15 30 45` (`lib/settings.js:17-24`). Each alarm
can be turned off (`ALARM_URGENT_HIGH`, `ALARM_HIGH`, `ALARM_LOW`, `ALARM_URGENT_LOW`).

**Keep.** Store one internal unit and convert for display. Do not guess the unit
from "below 30". Let the user set urgent and target in either unit, explicitly.

## Insulin on board

Pill shows insulin still active, in units. Not on unless `ENABLE` contains `iob`.

Prefer device-status IOB from the last 30 minutes (5 minutes of future clock skew
allowed). Loop IOB wins over pump IOB. Else the newest of OpenAPS `openaps.iob`,
Loop `loop.iob`, or `pump.iob` / `pump.iob.bolusiob` (`lib/plugins/iob.js:15`,
`lib/plugins/iob.js:23-38`, `lib/plugins/iob.js:58-143`). A treatment total, when
both exist, is stored as `treatmentIob` and is not the pill value.

With no recent device IOB, sum `calcTreatment` (`lib/plugins/iob.js:145-167`).
`dia` defaults to 3 hours (`lib/plugins/iob.js:172-176`). Scaled time:
`minAgo = (3 / dia) * minutes since bolus`, peak 75. Before the peak,
`x = minAgo / 5 + 1` and `iob = insulin * (1 − 0.001852 x² + 0.001852 x)`.
Until scaled minute 180, `x = (minAgo − 75) / 5` and
`iob = insulin * (0.001323 x² − 0.054233 x + 0.55556)`. Activity, used by COB,
is sensitivity times a triangle (`lib/plugins/iob.js:187-205`).

**Redesign.** Show a fresh pump or loop figure and name the source. A recomputed
value needs a documented curve and the profile duration, and must not hide beside
the pill as if it were the same number.

## Carbs on board

Pill shows grams still to absorb.

Device-status COB under 10 minutes old is shown as-is. OpenAPS `enacted.COB` or
`suggested.COB` beats Loop `loop.cob.cob`; the newer OpenAPS block wins, and a tie
goes to `suggested` (`lib/plugins/cob.js:41-52`,
`lib/client-core/devicestatus/cob.js:57-90`). AndroidAPS and Trio use this shape.

Otherwise, with profile `sens` and `carbratio`, each carb waits 20 minutes or until
the previous carb ends, then decays at `carbs_hr` g/h (`lib/plugins/cob.js:196-210`).
Insulin can extend that end: `liverSensRatio` 8 times average activity / sensitivity
× carb ratio (`lib/plugins/cob.js:127-161`). Grams left are
`min(carbs, hours left * carbs_hr)`. A finished carb zeros the running total
(`lib/plugins/cob.js:164-166`). `carbs_hr` has no numeric default
(`lib/profilefunctions.js:297-298`, `README.md:845`).

**Redesign.** Show a fresh controller COB with the device name. The treatment
fallback is order-dependent; if kept, show `carbs_hr`, ratio, and sensitivity.

## Bolus wizard preview

Estimates a correction bolus. Nightscout's own README says it is not a dosing
instruction (`README.md:474`).

`effect = iob * sens`. `outcome = scaledSGV − effect`. If outcome is above
`target_high`, `bolus = (outcome − target_high) / sens`. If outcome is below
`target_low`, the same toward `target_low`, negative (`lib/plugins/boluswizardpreview.js:164-200`).
If a basal rate exists, it also suggests a 30-minute and a 60-minute temp percent:
`round((basal/2 + bolus) / (basal/2) * 100)` and `round((basal + bolus) / basal * 100)`
(`lib/plugins/boluswizardpreview.js:202-211`). Carbs in the last 60 minutes are noted,
not subtracted (`lib/plugins/boluswizardpreview.js:169-174`).

Alarms: warn above `BWP_WARN` (0.50 U), urgent above `BWP_URGENT` (1.00 U), when BG
is above the high target. If BG is above target, IOB > 0, and the estimate is below
`BWP_SNOOZE` (0.10 U), high alarms snooze for `BWP_SNOOZE_MINS` (10)
(`lib/plugins/boluswizardpreview.js:106-114`, `lib/plugins/boluswizardpreview.js:223-229`).
Needs `iob` and profile `sens`, `target_high`, `target_low`.

**Redesign.** A single-user app can show "BG is this far from target after IOB" in
the active unit. Do not present it as a dose, and do not auto-snooze a low or a high
from this estimate.

## Basal profile

Pill shows current basal in U/h. Scheduled basal comes from the profile's `basal`
steps (seconds from midnight in the profile time zone)
(`lib/profilefunctions.js:150-167`, `lib/profilefunctions.js:309-310`).
An absolute temp replaces it. A percent temp is `basal * (100 + percent) / 100`.
A combo adds its relative U/h (`lib/profilefunctions.js:542-574`). The pill prefixes
`T` for a temp and `C` for a combo (`lib/plugins/basalprofile.js:16-30`). Tooltip
also shows sensitivity (converted if profile units ≠ display units), carb ratio,
time zone, and temp time left (`lib/plugins/basalprofile.js:65-110`).

An AndroidAPS profile switch with a percentage scales basal by `percentage/100`
and scales sensitivity and carb ratio by `100/percentage`. Its time shift is in
milliseconds and is applied in seconds-from-midnight (`lib/profilefunctions.js:182-191`,
`lib/profilefunctions.js:453-477`). On by default (`basal` in `DEFAULT_FEATURES`).
`BASAL_RENDER`: `none` (default), `default`, or `icicle` (`README.md:517`).

**Keep.** Basal, temp, and combo are core treatment data. Store rates as U/h.
Apply a profile percentage in one place and show it.

## Cannula, sensor, insulin, and battery age

Each pill is hours since the latest matching treatment.

| Pill | Treatment | Info | Warn | Urgent | Display |
|---|---|---|---|---|---|
| `cage` | Site Change | 44 h | 48 h | 72 h | hours (or days) |
| `sage` | Sensor Start or Sensor Change | 144 h | 164 h | 166 h | days and hours |
| `iage` | Insulin Change | 44 h | 48 h | 72 h | days and hours |
| `bage` | Pump Battery Change | 312 h | 336 h | 360 h | days (or hours) |

Sources: `lib/plugins/cannulaage.js:15-23`, `lib/plugins/sensorage.js:18-20`,
`lib/plugins/insulinage.js` (same hour defaults as cannula; urgent notify only in
the first 20 minutes of the threshold hour, `lib/plugins/insulinage.js:107-108`),
`lib/plugins/batteryage.js:17-21`. Alerts are off unless `*_ENABLE_ALERTS` is true.
Env names: `CAGE_*`, `SAGE_*`, `IAGE_*`, `BAGE_*`.

**Keep.** They are clock arithmetic on treatments the user already records.
Make the thresholds editable. Do not assume a 2-day site or a 7-day sensor.

## Loop, OpenAPS, override, pump, xDrip-js

These pills read `devicestatus`. They do not run a loop. All need `ENABLE` and,
except where noted, `DEVICESTATUS_ADVANCED`.

**Loop** (`loop`). Pill text is the app name, a status symbol, the time of the last
loop, and the last predicted glucose (`lib/plugins/loop.js:421-447`). Warn if the
last ok loop is older than `LOOP_WARN` (30 minutes), urgent after `LOOP_URGENT`
(60) (`lib/plugins/loop.js:25-27`, `lib/plugins/loop.js:538-544`). Alerts off unless
`LOOP_ENABLE_ALERTS`. Forecast points are the uploaded `predicted.values`, one point
per 5 minutes (`lib/plugins/loop.js:380-391`). Add `loop` to `SHOW_FORECAST` to draw
them. Remote carbs and bolus need Apple push key, key id, and team id
(`README.md:706-709`). **Keep** the status pill. **Drop** sending remote commands
through Apple push; that sends a command off the machine. A local note is enough.

**OpenAPS** (`openaps`). Covers OpenAPS, AndroidAPS, and Trio, which upload
`openaps`. Pill fields default to status symbol, status label, IOB, meal assist,
and RSSI (`lib/plugins/openaps.js:41-44`). Stale-loop warn 30 / urgent 60 minutes.
`OPENAPS_ENABLE_ALERTS` defaults false. Prediction colours are configurable;
coloured lines default on (`README.md:681-694`). Forecast points come from the
uploaded prediction arrays (`lib/plugins/openaps.js:378`). **Keep** as a status
pill. Do not recompute the loop.

**Override** (`override`). Shows an active Loop override: duration and, in mmol
mode, a converted correction range (`lib/plugins/override.js:10-40`). Reads
`loop.lastOverride`. No extra thresholds. **Keep.**

**Pump** (`pump`). Reservoir, battery, clock, status, device. Code default fields
are reservoir only; retro fields are reservoir and battery (`lib/plugins/pump.js:30-34`).
The README says `reservoir battery` and retro `reservoir battery clock`
(`README.md:669-670`). Thresholds in code: clock warn 30 / urgent 60 minutes,
reservoir warn 10 U / urgent 5 U, battery percent 30 / 20, voltage 1.35 / 1.30
(`lib/plugins/pump.js:47-57`). `PUMP_ENABLE_ALERTS` and `PUMP_WARN_ON_SUSPEND`
default false. **Keep.** Trust the code defaults, not the README line, until we
reimplement.

**xDrip-js** (`xdripjs`). CGM state, session age, transmitter id, noise, slope,
calibration age, voltages (`lib/plugins/xdripjs.js:223-297` region). Warn when
state is not OK, at most every `XDRIPJS_STATE_NOTIFY_INTRVL` hours (0.5), or when
voltage A is below `XDRIPJS_WARN_BAT_V` (300) or voltage B is 10 below that
(`lib/plugins/xdripjs.js:22-23`, `lib/plugins/xdripjs.js:164-171`). Alerts off
unless `XDRIPJS_ENABLE_ALERTS`. **Keep** for people who upload this shape. Hide it
when the fields are absent.

There is no separate AndroidAPS plugin. AAPS status is the OpenAPS pill plus the
profile-switch math above.

## Care Portal

A drawer of treatment types, not a calculation (`lib/plugins/careportal.js:6-8`).
Types and the fields each form offers (`lib/plugins/careportal.js:15-97`): BG Check,
Snack Bolus, Meal Bolus, Correction Bolus, Carb Correction, Combo Bolus,
Announcement, Note, Question, Exercise, Pump Site Change, CGM Sensor Start,
CGM Sensor Insert, CGM Sensor Stop, Pump Battery Change, Insulin Cartridge Change,
Temp Basal Start, Temp Basal End, Profile Switch, D.A.D. Alert. Stored in
`treatments` (`README.md:294`). On by default. `CAREPORTAL_EVENTTYPE_GROUPS` is a
TODO in the source and is not implemented (`lib/plugins/careportal.js:13`).

**Keep** as the way to record treatments. The age pills and IOB/COB depend on these
event names, so a redesign must keep the names or map them.

## Treatment notifications

When a treatment arrives, request an info notification and snooze alarms for
`TREATMENTNOTIFY_SNOOZE_MINS` (10). Boluses notify only at or above
`TREATMENTNOTIFY_INCLUDE_BOLUSES_OVER` (0 U). OpenAPS and Loop entries are ignored
unless the event is BG Check, Meal Bolus, Carb Correction, or Correction Bolus
(`lib/plugins/treatmentnotify.js:7-31`). Turned on automatically with careportal,
pushover, or maker.

**Redesign.** A local confirmation is enough. Do not snooze a glucose alarm because
a note was saved.

## Bolus drawing and bolus wizard drawer

`bolus` does not compute a dose. It chooses how a bolus label is drawn:
`BOLUS_RENDER_FORMAT` and `BOLUS_RENDER_FORMAT_SMALL` are `default`, `hidden`,
`concise`, or `minimal`. `BOLUS_RENDER_OVER` (0 U) picks which format applies to
larger boluses (`lib/plugins/bolus.js:11-16`). On by default.

`boluscalc` is an empty plugin so the settings drawer can hide the bolus wizard
(`lib/plugins/boluscalc.js:1-13`). The wizard itself is UI, not this file.

`profile` is an empty plugin that holds `PROFILE_HISTORY` and `PROFILE_MULTIPLE`
(both default off) (`lib/plugins/profile.js:1-14`, `README.md:447-448`).

**Keep** the rendering settings. **Redesign** the wizard as a normal screen, not a
plugin flag.

## Speech

Client-only. On a new SGV it speaks the display-unit glucose, the change, and IOB
if present (`lib/plugins/speech.js:46-69`). Every 5 minutes after that it speaks
how old the entry is. Alarms are spoken too (`lib/plugins/speech.js:27-29`).
Uses the Web Speech API. Needs `ENABLE=speech`. Server `LANGUAGE` selects the voice
(`README.md:742-743`).

**Keep.** Speech stays in the browser. Some browsers offer cloud voices, which send the spoken text (glucose) to the vendor; prefer voices with `localService` true and say so in the setting.

## Dexcom error codes

If the latest SGV is an error code, raise a notification. Known codes include
1 `?SN`, 5 `?NC`, 9 `?AD`, 10 `???`, 12 `?RF` (`lib/plugins/errorcodes.js:13-22`).
`ERRORCODES_INFO` defaults to `1 2 3 4 5 6 7 8`, `ERRORCODES_WARN` to off,
`ERRORCODES_URGENT` to `9 10` (`README.md:431-433`). On by default.

**Keep** as a display of the CGM's own code. Map codes to words. Do not invent
clinical meaning beyond what the CGM sent.

## Database size

Pill is logical MongoDB size versus `DBSIZE_MAX` (496 MiB). Yellow at
`DBSIZE_WARN_PERCENTAGE` (60), red at `DBSIZE_URGENT_PERCENTAGE` (75).
`DBSIZE_ENABLE_ALERTS` defaults false. `DBSIZE_IN_MIB` defaults false
(`lib/plugins/dbsize.js:13-20`). On and shown by default.

**Drop.** t1scout uses SQLite. A disk-space warning can be a later ops task, not
this pill.

## Webhook

On each new SGV after process start, POST JSON
`{"source":"nightscout","mgdl":…,"mills":…,"iso":…}` to
`WEBHOOK_PROTOCOL://WEBHOOK_HOST:WEBHOOK_PORT/WEBHOOK_PATH`. Defaults:
`http://localhost:3000/nightscout`. The body is always mg/dL. Timeout 5 seconds.
Retry on the next cycle if the response is not 2xx. No token on the request
(`lib/plugins/webhook.js:32-40`, `README.md:770-777`). Off unless `ENABLE` contains
`webhook`. Server only (`lib/plugins/index.js:102-107`).

**Redesign.** A local display is reasonable. Default it off. Document that the body
is mg/dL even when the user works in mmol/L. If the URL is not the local machine,
say that glucose is leaving the box. Do not send a secret in the query string.

## Pushover and IFTTT Maker

Both listen for the same notification bus and send it off the machine.

**Pushover** (`pushover`). Sends title, message, and sound to pushover.net.
Warn and urgent use emergency priority, 15-minute expiry, retry 2 minutes (urgent)
or 15 minutes (warn). The callback URL is `BASE_URL` plus
`/api/v1/notifications/pushovercallback`, signed with the API secret
(`lib/plugins/pushover.js:29-48`). Keys: `PUSHOVER_API_TOKEN`, `PUSHOVER_USER_KEY`,
optional `PUSHOVER_ALARM_KEY` and `PUSHOVER_ANNOUNCEMENT_KEY`. A key of `off`
disables that stream (`README.md:798-812`). Enabled by the token even without
`ENABLE`.

**Maker** (`maker`). POST to IFTTT Webhooks. Events are prefixed `ns-`:
`ns-event`, `ns-allclear`, `ns-info`, `ns-warning`, `ns-urgent`, plus plugin events
(`README.md:828-833`). `MAKER_KEY` and optional `MAKER_ANNOUNCEMENT_KEY`.
All-clear is sent at most every 30 minutes (`lib/plugins/maker.js:20-21`).
Needs `ENABLE=maker`.

**Drop both.** They send glucose, alarm text, and treatment text to a third party.
A local notification does the same job. If a later ticket adds an optional push,
it needs a clear privacy step before the first send, and it must not be on by default.

## Alexa and Google Home

`alexa` answers voice queries. It is loaded only when enabled
(`lib/server/bootevent.js:294-299`) and exposes `/alexa`
(`lib/api/index.js:168`). `googlehome` is the same pattern (`lib/api/index.js:172`).
The README marks Google Home broken because Google removed conversational actions
(`README.md:737-740`). Both can read IOB, COB, AR2, raw BG, and basal through
`virtAsst` handlers on those plugins.

**Drop.** They send questions and answers through Amazon or Google. Google Home
does not work.

## Bridges and Connect

These pull glucose from a vendor cloud into Nightscout. They are importers, not
pills.

**Bridge** (deprecated). Dexcom Share username and password. Interval
`60000 * 2.6` ms. `BRIDGE_MAX_COUNT` 1, `BRIDGE_FIRST_FETCH_COUNT` 3,
`BRIDGE_MAX_FAILURES` 3, `BRIDGE_MINUTES` 1440 (`lib/plugins/bridge.js:44-62`).
The README says the interval is 150000 ms (`README.md:642`). Unless
`DEXCOM_BRIDGE_USE_LEGACY` is true, those settings are copied onto Connect
(`lib/server/bridge-connect-compat.js:10-32`).

**MiniMed Connect** (deprecated). CareLink username and password. Interval 60000 ms,
`MMCONNECT_SGV_LIMIT` 24, `MMCONNECT_MAX_RETRY_DURATION` 32
(`README.md:650-662`). Started from `lib/server/bootevent.js:430-434`.

**Connect.** `ENABLE=connect` and `CONNECT_SOURCE` of `nightscout`, `dexcomshare`,
`glooko`, `linkup`, or `minimedcarelink` (`README.md:524-632`). The implementation
is the npm package `nightscout-connect` 0.1.0 (`package.json:140`). It is not in
this tree. See `U-features-1`.

**Food** is a collection and API (`lib/api/food/index.js`), shown in the bolus UI
when `food` is in `ENABLE` (`lib/client/index.js:1323-1324`). It does not compute
a dose.

**CORS.** If `cors` is enabled, `Access-Control-Allow-Origin` is
`CORS_ALLOW_ORIGIN` or `*` (`lib/server/app.js:210-211`).

**Runtime state** stores `sbx.runtimeState` for other code. No pill
(`lib/plugins/runtimestate.js:6-16`). On by default.

**Drop** Bridge, MiniMed, and Connect. t1scout receives uploads. It does not log
into Dexcom, Glooko, Libre, CareLink, or another Nightscout. **Redesign** food as
a local list if the bolus screen needs it. **Drop** runtime
state as a user-facing feature. **Redesign** CORS: off by default, with an explicit origin allowlist instead of `*`; Nightscout Reporter (a browser app, see the client survey for #13) needs it.

## Reports

Reports are client pages under `lib/report_plugins/`. They are not gated by
`ENABLE` (`lib/report_plugins/index.js:11-22`). They read SGV history already in
the browser. Low / in range / high use the report's target low and target high
(`options.targetLow`, `options.targetHigh`), which follow the BG thresholds.
`sgv` in these files is the display-unit value. `bgValue` is the original mg/dL
(`lib/report_plugins/dailystats.js:111-114`).

**Day to day** (`daytoday`). One chart per day: glucose, optional basal, bolus,
carbs, IOB, COB, predictions. Footer can show average total daily insulin, basal
percent, and carbs (`lib/report_plugins/daytoday.js:91-118`). The Y domain is
36–420 mg/dL, or −40–420 when basal is drawn, then scaled
(`lib/report_plugins/daytoday.js:190-193`).

**Daily stats** (`dailystats`). Per day: percent low, in range, high, count, min,
max, mean, standard deviation, 25th, median, 75th. DCCT estimate
`(meanMgdl + 46.7) / 28.7`. IFCC `(DCCT − 2.15) * 10.929`
(`lib/report_plugins/dailystats.js:87-132`).

**Distribution** (`glucosedistribution`). Drops `bgValue` < 39 and duplicate times
(`lib/report_plugins/glucosedistribution.js:145-168`). Low is `0 < sgv < targetLow`,
normal is `targetLow ≤ sgv < targetHigh`, high is the rest
(`lib/report_plugins/glucosedistribution.js:269-279`). Same A1c pair per range.
Steep-step percents use 6 and 11 mg/dL per 5 minutes (`t1`, `t2` at
`lib/report_plugins/glucosedistribution.js:364-405`; nearby comments say 5 and 10).
GVI is path length of (minutes, mg/dL delta) over the straight line. PGS is
`GVI * meanMgdl * (1 − time in range)`. RMS is the root mean square outside target.
GMI is `3.31 + 0.02392 * meanMgdl`. Revised GMI is `2.879 + 0.023 * meanMgdl`
(`lib/report_plugins/glucosedistribution.js:424-445`).

**Hourly stats** (`hourlystats`). Per clock hour: count, floored mean, min, 25th,
median, 75th, max, standard deviation (`lib/report_plugins/hourlystats.js:52-115`).

**Percentile chart** (`percentile`). By time of day: 10th, 25th, 50th, 75th, 90th
(`lib/report_plugins/percentile.js:79-91`).

**Week to week** (`weektoweek`) overlays weeks. No summary statistic
(`lib/report_plugins/weektoweek.js:16-39`). **Weekly distribution** (`success`)
splits history into 7-day blocks (points before `1390000000000` are ignored) and
colours percent low, in range, high, deviation, quartiles, and mean against the
block average (`lib/report_plugins/success.js:48-70`, `lib/report_plugins/success.js:94-137`).

**Calibrations** lists Sensor Start, Sensor Change, and meter calibrations
(`lib/report_plugins/calibrations.js:27-40`). **Treatments** is an editable table
(`lib/report_plugins/treatments.js:7-24`). **Profiles** renders saved profiles,
including `carbs_hr` (`lib/report_plugins/profiles.js:86`). **Loopalyzer** is one
day of glucose, predictions, basal, temp delta, IOB, and COB
(`lib/report_plugins/loopalyzer.js:1108-1250`).

**Redesign** as three views: a day chart (glucose, treatments, basal), time in
range in the active unit, and a daily table (min, max, mean, time in range).
Compute A1c and GMI from a documented mg/dL mean and label them as estimates.
**Drop** GVI, PGS, and the steep-step counters until someone asks. **Drop**
week-to-week as its own page. **Keep** a profile viewer and a treatment list.

## Unknowns

`U-features-1`: Connect's fetch, retry, and field mapping live in the
`nightscout-connect` package, which is not in the pinned tree. Only the README
settings and the package name `nightscout-connect@0.1.0` were visible.

`U-features-2`: Before a CircadianPercentageProfile lookup, `getValueByTime` adds
`offset * times.hours(offset).msecs` (`lib/profilefunctions.js:136-137`).
`times.hours(n).msecs` is `n * 3_600_000` (`lib/times.js:14-17`), so the shift is
`offset²` hours. Whether that is intended is not stated. AndroidAPS uses a
different shift (`lib/profilefunctions.js:155-157`).

`U-features-3`: The numeric default of `carbs_hr` when the profile field is missing
is not in `getCarbAbsorptionRate`. Callers receive whatever `getValueByTime` returns,
which can be the raw container or a parsed float (`lib/profilefunctions.js:162-197`).

## Decisions for the maintainer

1. Match uploaded-data pills. Do not reimplement AR2, Pushover, IFTTT, Alexa, Google Home, or the cloud bridges.
2. Store glucose in one unit. Convert at the edge. Do not copy the "below 30 means
   mmol/L" rule.
3. IOB and COB: show a fresh device number and label anything we compute.
4. Reports: day view, time in range, daily summary. Leave GVI, PGS, and AR2 out.
5. Where this file and the README disagree, the code at this commit wins.
