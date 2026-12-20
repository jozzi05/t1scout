# Client survey: Glance (Fitbit)

How the Glance Fitbit watch face talks to Nightscout: what it reads, how it authenticates and how it reacts to
errors. Summary and comparison with other clients: [README.md](README.md).

## Source

| | |
|---|---|
| Repository | `Rytiggy/Glance` (branch `main`) |
| Commit | `26647db2837ceaa43d4265f594e7336cd5f3c3cc` (`26647db`, committed 2024-11-05) |
| Read on | 2026-12-20 |

Citations are `path:line` in that commit, with these abbreviations:

| Short | Path |
|---|---|
| `SET` | `modules/companion/settings.js` (data source, URLs) |
| `FE` | `modules/companion/fetch.js` (HTTP) |
| `STD` | `modules/companion/standardize.js` (fields read, units) |
| `CI` | `companion/index.js` (companion polling) |
| `APP` | `app/index.js` (watch side) |

Glance is a Fitbit watch face (103 stars, 73 forks on 2026-12-20). The watch itself has no network: a
**companion** script in the Fitbit phone app does the HTTP calls and sends the result to the watch. Nightscout is
one of several data sources (others: Dexcom Share, xDrip+ and Spike local web servers, a custom URL). Towards
Nightscout it is a **read-only follower** that uses the **non-API `/pebble` endpoint** and **`/api/v2/properties`**.
No `/api/v1`, v3 or socket.io use was found.

## Configuration and base URL

- Settings: site name, a host suffix (default `herokuapp.com`, or empty for a full URL) and an optional access
  token (`SET:39-85`).
- With a host suffix, the URL is `https://<name>.<host>`; with an empty suffix the typed value is used as the
  base, so a sub-path is kept (`SET:87-109`).

## Authentication

| How | Source |
|---|---|
| `?token=<access token>` on `/pebble` only | `SET:79-85`, `SET:88-91`, `SET:97-102` |
| **none** on `/api/v2/properties`: the token is not appended | `SET:92-94`, `SET:104-108` |

No `api-secret` header is ever sent. On a site that is not world-readable, `/api/v2/properties` is therefore
anonymous and fails; Glance then shows the reading without the extra data (see Error handling).

## Endpoints

| # | Purpose | Request | When | Source |
|---|---|---|---|---|
| GL1 | readings for the graph, current reading, IOB/COB | `GET /pebble?count=47[&token=…]` | every refresh | `SET:20`, `SET:87-102`, `CI:72-77` |
| GL2 | predictions, loop status, basal, uploader battery, sensor age, raw BG | `GET /api/v2/properties` (no query, no auth) | with GL1 | `SET:92-94`, `SET:104-108`, `CI:75-77` |

- Pinned Nightscout serves `/pebble` with up to `count` readings from its in-memory data, newest first, with the
  extra fields (`bgdelta`, `battery`, `iob`, `cob`, `bwp`, `bwpo`) on the first one only
  (`lib/server/pebble.js:28-32`, `:70-135`, `:212-213`). Glance asks for 47 (about 4 hours at 5 minutes).
- Pinned Nightscout returns the whole sandbox `properties` object on `/api/v2/properties`, filtered by
  `filteredSettings` (`lib/api2/properties.js:50-93`).

## Fields read

- `/pebble` (GL1): `bgs[].sgv` (graph), `bgs[0].bgdelta`, `bgs[0].datetime`, `bgs[0].direction`, `bgs[0].iob`,
  `bgs[0].cob` (`STD:43-62`, `STD:260-282`, `modules/app/alerts.js:42`, `:51`, `APP:206-232`).
- `/api/v2/properties` (GL2), every key optional, each checked before use (`STD:583-670`):
  `ar2.forecast.predicted[].mgdl`, `loop.lastPredicted.values`, `loop.display.label`,
  `openaps.lastPredBGs.IOB` / `.aCOB`, `openaps.status.label`, `rawbg.mgdl`, `basal.display`, `upbat.display`,
  `sage["Sensor Start"].display`.

## Units

Glance has its own unit setting and converts on the phone. It detects the site's units from the data: a current
`sgv` below 25 is taken as mmol/L and converted to mg/dL (×18.018) first (`STD:48-53`, `STD:272-281`, `STD:529-532`).
This matches pinned Nightscout, which sends `sgv` as a mg/dL **string** on mg/dL sites and as an mmol/L number on
mmol sites (`lib/server/pebble.js:36-47`, `:212`). Prediction values from properties are read as mg/dL
(`ar2…mgdl`; Loop and OpenAPS predictions are mg/dL in their devicestatus).

## Scheduling

- The companion wakes every **5 minutes** (`CI:128-138`).
- The watch also asks the companion for fresh data every **3 minutes** while the face runs (`APP:446-451`,
  `modules/app/transfer.js:26`), and on settings changes (`CI:118-120`). Each request fetches GL1 and GL2.

## Error handling

- A response must have a `Content-Type` containing `application/json` or `text/html`; any other type is an error
  (`FE:46-56`). Non-2xx JSON responses are rejected with the status (`FE:58-72`).
- An error on GL1 is shown on the watch as `E<status>`; an error on GL2 only drops the extra data (`STD:350-366`,
  `STD:43`, `STD:583`).

## What t1scout must provide for Glance

- `GET /pebble` with `count` and `?token=`, answering `Content-Type: application/json`, with `bgs[]` (`sgv`,
  `datetime`, `direction`) and `bgdelta`, `iob`, `cob` on `bgs[0]`, and the same units rule as Nightscout
  (mg/dL string or mmol/L number).
- `GET /api/v2/properties` for anonymous callers on sites with public read. On sites without public read Glance
  works without it.

## Unknowns

| ID | Question | Why it matters |
|---|---|---|
| U-glance-1 | Which `/api/v2/properties` keys does pinned Nightscout return with default plugins (`ar2`, `basal`, `upbat`, `sage`, `rawbg`, `loop`, `openaps`), and in which shapes? | Decides which keys t1scout must produce for Glance's optional fields. |
| U-glance-2 | Does the Fitbit companion `fetch` send any `Accept` header? | `/pebble` ignores it in pinned Nightscout, so only relevant if t1scout negotiates. |
