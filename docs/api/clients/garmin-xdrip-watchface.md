# Client survey: Garmin xDrip+/Spike/Nightscout watch face

How the open-source Garmin Connect IQ watch face by `swissalpine` talks to Nightscout. It is the only Garmin
Nightscout client with current public source found for this survey; the closed-source Garmin apps are in
[watch-closed-source.md](watch-closed-source.md). Summary and comparison with other clients: [README.md](README.md).

## Source

| | |
|---|---|
| Repository | `swissalpine/Garmin-xDrip-Watchface` (branch `master`) |
| Commit | `206f6173eea9595389a19735c56692f81bc04220` (`206f617`, committed 2026-11-21) |
| Read on | 2026-12-20 |

Citations are `path:line` in that commit, with these abbreviations:

| Short | Path |
|---|---|
| `BG` | `source/CGMWatchfaceBG.mc` (background request) |
| `APP` | `source/CGMWatchfaceApp.mc` (scheduling) |
| `VIEW` | `source/CGMWatchfaceView.mc` (fields, units) |

The older repository `swissalpine/GARMIN-xDrip-Spike-Nightscout-Watchface` (31 stars on 2026-12-20, head `07921d7`)
holds only a `README.md`, no source, so it was not surveyed separately. Nightscout's watch page lists
"xDrip/Nightscout watchfaces" under Garmin (`https://nightscout.github.io/nightscout/wearable/`, read 2026-12-20);
whether that store listing is this code is not stated (U-watch-4 in [watch-closed-source.md](watch-closed-source.md)).

The face runs a Connect IQ **background** task on the watch; Garmin's phone app performs the web request. Data
sources: xDrip+, AAPS or Spike local web servers on the phone, or Nightscout (`BG:47-75`). Towards Nightscout it
is a **read-only follower of one v1 endpoint**. No `/pebble`, v2, v3 or socket.io use.

## Configuration and authentication

- Settings: data source, Nightscout host **without** `https://` or `/api/v1`, optional access token
  (`resources/settings/properties.xml:2-4`, `README.md:69-87`). The URL is `https://` + the typed value, so a
  sub-path typed after the host is kept (`BG:67-70`).

| How | Source |
|---|---|
| `?token=<access token>` when the "Nightscout with token" source is chosen | `BG:71-74` |

No `api-secret` header. Without a token the site needs public read.

## Endpoints

| # | Purpose | Request | Source |
|---|---|---|---|
| GA1 | recent readings | `GET /api/v1/entries/sgv.json?count=11[&token=…]`, `Content-Type: application/x-www-form-urlencoded`, JSON response expected | `BG:69-80` |

## Fields read

`date` (ms, as a number), `sgv`, and on the first entry `delta`, `units_hint`, `iob`, `cob`, `tbr`, `aaps`, `aaps-ts`
when present (`BG:86-118`). The trend arrow is computed from the first two readings, or from `delta`
(`VIEW:206-224`). `direction` is not read.

## Units

`units_hint` (an xDrip+ web-server field; Nightscout entries normally don't have it) switches the display to mmol/L
when it is `"mmol"` (`VIEW:202-205`). Otherwise the face's own unit setting applies
(`resources/settings/properties.xml:5`). `sgv` is read as mg/dL.

## Scheduling

One request about every **5 minutes**, aligned to the reading time: when the newest reading is more than 40 s old
the next request is shifted (up to 10 minutes) to just after the next expected reading; on error, again in
5 minutes (`APP:84-122`).

## Error handling

Only HTTP **200** with a non-empty JSON array whose first item has `date` counts; anything else is shown as the
response code (`BG:86-121`, `APP:85`, `APP:115-119`).

## What t1scout must provide

- `GET /api/v1/entries/sgv.json?count=11` with `?token=`, answering a JSON array with numeric `date` and `sgv`.

## Unknowns

| ID | Question | Why it matters |
|---|---|---|
| U-garmin-xdrip-1 | Does Connect IQ reject a JSON response whose `Content-Type` is not exactly `application/json` (e.g. with `; charset=utf-8`)? | Connect IQ expects the declared response type; pinned Nightscout's exact header should be matched until this is settled by a capture. |
