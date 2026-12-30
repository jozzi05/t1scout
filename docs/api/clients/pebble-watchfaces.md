# Client survey: Pebble watch faces (urchin, cgm-pebble)

How the two open-source Pebble watch faces talk to Nightscout. They are covered together because both are old,
both run their HTTP calls in PebbleKit JS on the phone, and `/pebble` was made for them. Summary and comparison
with other clients: [README.md](README.md).

Nightscout's watch page lists urchin and points Pebble users to `rebble.io` for watch faces
(`https://nightscout.github.io/nightscout/wearable/`, read 2026-12-20; no page date, footer © 2024).

## Sources

| | urchin | cgm-pebble |
|---|---|---|
| Repository | `mddub/urchin-cgm` (branch `master`) | `nightscout/cgm-pebble` (branch `master`) |
| Commit | `eb59b66f2ca8592ab854b2355b2622d0b5bcdf1f` (`eb59b66`, committed 2016-11-24) | `ed9366d7f49bd4bb51b350ce34b225286f7baecd` (`ed9366d`, committed 2015-11-23) |
| Read on | 2026-12-20 | 2026-12-20 |

Abbreviations: `UD` = `src/js/data.js` (urchin), `CP` = `src/js/pebble-js-app.js` (cgm-pebble).

## urchin

urchin ("Urchin CGM": graph of recent readings, configurable status line) is a **read-only follower of API v1**.
`/pebble` is used only for two optional status-line choices.

### Configuration and authentication

- One setting, the Nightscout URL; every path is appended to it, so a sub-path is kept (`UD:137`, `UD:737`).
- **No credential is ever sent**: there is no token or secret handling for Nightscout (the only credentials in
  `UD` are Dexcom Share's, `UD:974-1027`). A `?token=` typed into the URL would end up before the path and break
  every request. urchin therefore needs a site with **public read**.

### Endpoints

| # | Purpose | Request | Source |
|---|---|---|---|
| U1 | readings | `GET /api/v1/entries/sgv.json?count=1000&find[date][$gt]=<ms>` | `UD:730-744` |
| U2 | temp basals | `GET /api/v1/treatments.json?find[eventType]=Temp+Basal&count=<n>[&find[created_at][$gt]=<newest>]` | `UD:746-750`, `UD:720-728` |
| U3 | uploader battery | `GET /api/v1/devicestatus.json?find[$or][0][uploaderBattery][$exists]=true&find[$or][1][uploader][$exists]=true&count=<n>` | `UD:755-758` |
| U4 | calibrations (raw BG) | `GET /api/v1/entries/cal.json?count=<n>` | `UD:763-766` |
| U5 | boluses | `GET /api/v1/treatments.json?find[insulin][$exists]=true&count=<n>` | `UD:771-775` |
| U6 | OpenAPS / Loop status | `GET /api/v1/devicestatus.json?find[openaps][$exists]=true…`, `?find[loop][$exists]=true&find[loop.failureReason][$not][$exists]=true…`, `?find[loop.enacted][$exists]=true…` | `UD:780-800` |
| U7 | profile (basal schedule) | `GET /api/v1/profile.json` | `UD:809` |
| U8 | IOB (and COB) on the status line | `GET /pebble` (no query) → `bgs[0].iob`, `bgs[0].cob` | `UD:136-175`, `UD:682-683` |

- U2–U7 run only for the graph or status-line options that need them (`UD:676-695`). U2–U6 add
  `find[<date key>][$gt]=<newest cached>` once their cache has data (`UD:720-728`).
- Every GET sends `Cache-Control: no-cache` (`UD:115-117`).
- U3 and U6 use `$or`, `$exists` and `$not` in `find`. t1scout accepts `$or` and `$exists`; `$not` gets the same 400 as
  from Nightscout (v1-query-042), so U6 behaves exactly as it does against Nightscout.
- U8 reads `iob` and `cob` with `parseFloat`, so string or number both work (`UD:150-170`).

### Units and scheduling

- A user setting converts mg/dL to mmol/L on the phone (`UD:260`, `UD:574`). Values are read as mg/dL.
- The watch asks for data about **5.5 minutes** after the last reading, every 15 s while it is late, or every
  minute if "update every minute" is on (`src/config.h:10`, `src/comm.c:115-129`).

## cgm-pebble

cgm-pebble is the original Nightscout Pebble face (2015). It reads **one URL that the user types in full**
(normally `https://<site>/pebble`) and does nothing else.

- Request: `GET <configured endpoint>` (`CP:336`), stored from the configuration page (`CP:496-506`). No header or
  token is added; a `?token=` typed into the URL is sent as typed.
- Fields read: `bgs[0].sgv`, `bgs[0].direction`, `bgs[0].datetime`, `bgs[0].bgdelta`, `bgs[0].battery`,
  `bgs[0].iob`, `bgs[0].filtered`, `bgs[0].unfiltered`, `bgs[0].noise`, and `cals` (`CP:62-120`).
- Only HTTP **200** is accepted; a request taking longer than 59 s shows "OFF" (`CP:43-56`).
- A request is made whenever the watch sends an app message (`CP:490-494`).

## What t1scout must provide

- urchin: the v1 reads above, anonymous (public read), with `$or`/`$exists`/`$not` in `find`; optionally
  `GET /pebble` with `iob`/`cob` on `bgs[0]`.
- cgm-pebble: `GET /pebble` with the fields above and `?token=` auth.

## Unknowns

| ID | Question | Why it matters |
|---|---|---|
| U-pebble-1 | Are urchin or cgm-pebble still installable and used (Rebble store, current Pebble-compatible hardware)? | Both repositories are unmaintained since 2016 and 2015; they argue for `/pebble` only if they still have users. |
| U-pebble-2 | How often does cgm-pebble's watch side send the app message that triggers a request? | Polling load; the C side (`src/cgm.c`) was not traced. |
