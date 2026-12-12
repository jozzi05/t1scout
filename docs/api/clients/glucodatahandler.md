# Client survey: GlucoDataHandler

How GlucoDataHandler talks to Nightscout: what it reads, what it writes, how it authenticates and how it reacts to
errors. Summary and comparison with other clients: [README.md](README.md).

## Source

| | |
|---|---|
| Repository | `pachi81/GlucoDataHandler` (branch `master`) |
| Commit | `c1753629f7d24dfcb673215fb7cd9ed4d8c33892` (`c175362`, committed 2026-12-11) |
| Read on | 2026-12-12 |

Citations are `path:line` in that commit, with these abbreviations:

| Short | Path |
|---|---|
| `NST` | `common/src/main/java/de/michelinside/glucodatahandler/common/tasks/NightscoutSourceTask.kt` (reads) |
| `DST` | `common/src/main/java/de/michelinside/glucodatahandler/common/tasks/DataSourceTask.kt` (polling, errors) |
| `NU` | `mobile/src/main/java/de/michelinside/glucodatahandler/transfer/NightscoutUploader.kt` (upload) |

GlucoDataHandler (GDH) is an Android hub that collects glucose from many sources and shows it on the phone,
**Wear OS watches and complications**, Android Auto and widgets. Nightscout's own docs list it both as a follower
and as a Wear OS option. Towards Nightscout it is a **follower** (reads the current reading, recent entries and
IOB/COB) and optionally an **uploader** of entries. It uses API v1 and the **non-API `/pebble` endpoint**. No
socket.io, v2 or v3 use was found.

Out of scope: GDH also reads Juggluco's local web server, and can itself serve a Nightscout-like endpoint to xDrip+
on the phone (`common/src/main/java/de/michelinside/glucodatahandler/common/receiver/GlucoseDataReceiver.kt:110-121`,
`mobile/src/main/java/de/michelinside/glucodatahandler/xdripserver/XDripServer.kt:127-140`).

## Configuration and base URL

- Settings: URL (trimmed, trailing `/` removed), API secret, access token, and "IOB/COB" on/off (`NST:120-149`).
- Request URL: base URL + endpoint, **keeping any sub-path**, plus `?token=` or `&token=` when a token is set
  (`NST:153-162`, `NU:53-62`).
- HTTPS certificates are **not checked** for Nightscout reads (`NST:118`) or uploads (`NU:174`, last argument).

## Authentication

| How | Source |
|---|---|
| `api-secret: <SHA-1 hex of the API secret>` when a secret is set | `NST:126`, `NST:164-170`, `NU:64-73` |
| `?token=<access token>` when a token is set (both may be sent) | `NST:153-162`, `NU:53-62` |

## Endpoints

| # | Purpose | Request | When | Source |
|---|---|---|---|---|
| G1 | fill the graph | `GET /api/v1/entries/sgv.json?find[date][$gt]=<ms>&count=<minutes since then>` | when local history has a gap | `NST:33`, `NST:80-90`, `NST:93-99` |
| G2 | current reading + IOB/COB | `GET /pebble` (no query) | every poll | `NST:31`, `NST:101` |
| G3 | current reading (fallback) | `GET /api/v1/entries/current.json` | when G2 gave nothing usable | `NST:32`, `NST:101-113` |
| G4 | upload readings | `POST /api/v1/entries`, array, with `Content-Type` and `Accept: application/json` | new values in the local database (last 24 h, after the last uploaded time) | `NU:64-73`, `NU:100-109`, `NU:144-175` |

- **G2 is not under `/api`.** Pinned Nightscout serves `/pebble` with permission `api:pebble,entries:read`
  (`lib/server/app.js:297`, `lib/server/pebble.js:204-217`). Without a `count` query it returns one reading.
  Without `units=` the values follow the site's units (`lib/server/pebble.js:212-213`).
- **G1's `count` is minutes, not readings**, rounded half up (`NST:81`). Pinned Nightscout returns at most that many
  readings newer than the bound, which is enough at one reading per minute or slower.

## Fields read

- `/pebble` (G2): `bgs[0].datetime` (ms), `bgs[0].sgv`, `trend` or `direction`, `device`, and with IOB/COB on, `iob` and
  `cob` (`NST:230-275`, `NST:35-54`). Nightscout sends `sgv` as a **string** in mg/dL, or as an mmol/L number on an
  mmol site (`lib/server/pebble.js:36-47`). GDH treats a value in mmol range as mmol/L and converts it
  (`NST:277-288`). `iob` and `cob` appear only when the `iob` and `cob` plugins are enabled
  (`lib/server/pebble.js:102-126`, `:210-211`).
- Entries (G1, G3): `sgv`, `date` (ms), `type` (must be `sgv`), `device`, `trend` or `direction`
  (`NST:172-228`, `NST:294-303`). G3 relies on `/entries/current` giving `type: "sgv"` (`v1-entries-011`).

## Fields written (G4)

`sgv` (mg/dL), `date` (ms), `dateString` (ISO from `Instant`), `device` (app name), `type: "sgv"`, `noise: 1`,
`rssi: 100`, `filtered` and `unfiltered` (`sgv` × 1000), `direction`, and **`delta`** (mg/dL with three decimals)
(`NU:150-172`, `NU:116-142`). No `_id`.

## Scheduling

- Poll interval: **1 minute** by default, 1–15 minutes configurable (`common/src/main/res/xml/sources_online.xml:4-12`).
  After "no new value", no connection or a 5xx, the next poll is in 1 minute; after **429** with a 1-minute
  interval, the next is in 5 minutes (`DST:270-284`, `DST:500-509`).
- Upload: on each change of the local database (`NU:75-88`).

## Error handling

- Reads: a missing body with HTTP ≥ 300 stops the poll; the error code is shown in the app (`NST:104-106`,
  `DST:257-267`).
- Upload: only **200** counts as success. Anything else, including 201, is shown as an error and retried with the
  next data change, from the last confirmed time (`NU:174-183`, `NU:198-206`).

## What t1scout must provide for GlucoDataHandler

- `GET /pebble` with `bgs[0]` fields `sgv`, `datetime`, `trend`, `direction`, `device`, and `iob`/`cob` when
  available, with the same units rules as Nightscout.
- `GET /api/v1/entries/current.json`, `GET /api/v1/entries/sgv.json` with `find[date][$gt]` and `count`.
- `POST /api/v1/entries` answering exactly **200**, accepting `delta` and `rssi`.
- `api-secret` SHA-1 and `?token=` auth; access to `/pebble` for a read-only token.

## Unknowns

| ID | Question | Why it matters |
|---|---|---|
| U-gdh-1 | Exact `/pebble` response of pinned Nightscout with and without the `iob`/`cob` plugins, on mg/dL and mmol sites (types of `sgv`, `iob`, `cob`, `bgdelta`, `battery`). | `/pebble` is in no spec yet; GDH, and probably watch faces, depend on it. |
| U-gdh-2 | Confirm that pinned Nightscout reads the permission `api:pebble,entries:read` as "`api:pebble:read` or `api:entries:read`" (Shiro comma syntax), so a token with only `api:entries:read` may call `/pebble`. | A follower token rejected on `/pebble` would make GDH fall back to G3 and lose IOB/COB. |
