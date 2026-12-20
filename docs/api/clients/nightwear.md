# Client survey: NightWear (Wear OS)

How the NightWear Wear OS watch face, complication and tile talk to Nightscout. Summary and comparison with other
clients: [README.md](README.md).

## Source

| | |
|---|---|
| Repository | `rahim/nightwear` (branch `master`) |
| Commit | `238960abac7a6abbeaa82ba746c5e3f4283bad82` (`238960a`, committed 2022-11-29) |
| Read on | 2026-12-20 |

Citations are `path:line` in that commit under `app/src/main/java/im/rah/nightwear/`, with these abbreviations:

| Short | Path |
|---|---|
| `BGS` | `BloodGlucoseService.kt` (polling, request) |
| `BG` | `BloodGlucose.kt` (parsing) |
| `VAL` | `NightScoutDomainValidator.kt` (URL check in settings) |

NightWear is a **standalone** Wear OS app: the watch calls Nightscout itself, without a phone app. It provides a
watch face, a complication and a tile (12 stars, 9 forks on 2026-12-20). Nightscout's watch page lists it under
Wear OS (`https://nightscout.github.io/nightscout/wearable/`, read 2026-12-20). Towards Nightscout it is a
**read-only follower of API v1**, and it parses the **tab-separated text** format. No `/pebble`, v2, v3 or socket.io
use was found.

## Configuration and authentication

- Settings: Nightscout base URL and an optional API secret (`BGS:59-60`, `BGS:88-96`). Paths are appended, so a
  sub-path is kept (`BGS:98-100`).

| How | Source |
|---|---|
| `API-SECRET: <SHA-1 hex of the entered secret>` when one is set | `BGS:102-104`, `BGS:155-164`, `VAL:57-64` |

No `?token=` support. A user can still enter an access token as the "secret": its SHA-1 resolves as a token in
pinned Nightscout (`lib/authorization/index.js:200-206`, `lib/authorization/storage.js:290`, `:386`).

## Endpoints

| # | Purpose | Request | When | Source |
|---|---|---|---|---|
| W1 | URL and secret check | `GET /api/v1/status.json`; success if the body contains `nightscout`; 401 = wrong secret | settings | `VAL:19`, `VAL:34-55` |
| W2 | recent readings | `GET /api/v1/entries/sgv` (**no suffix, no query, no `Accept`**) | see Scheduling | `BGS:42`, `BGS:98-100`, `BGS:131-153` |

- **W2 relies on the default text format.** Without a suffix or `Accept`, pinned Nightscout answers
  tab-separated text with five quoted columns and no header, and with no `count` it returns 10 records
  (`v1-entries-020`, `v1-entries-021`, `v1-entries-001`). NightWear splits each line on tabs, strips the quotes and reads
  column 2
  (`date`, ms), column 3 (`sgv`, integer mg/dL) and column 4 (`direction`) (`BG:37-57`). **If t1scout answered
  JSON here, NightWear would show nothing.**
- A `direction` that is not one of its enum names (after `" "` → `_`) makes the line, and so the whole response,
  fail to parse (`BG:45-53`, `BGS:135-146`).

## Units

Values are read as mg/dL. The display converts to mmol/L with 18.0182, by a setting
(`BG:33`, `BloodGlucoseDelta.kt:9-26`, `BloodGlucoseDeltaPresenter.kt:7-30`).

## Scheduling

A 15-second timer checks; a request is made only when the newest reading is at least **5 minutes** old, and at
most once per 30 s (`BGS:40`, `BGS:62`, `BGS:106-121`).

## Error handling

Errors and parse failures are only logged; the last data stays on screen (`BGS:143-153`).

## What t1scout must provide for NightWear

- `GET /api/v1/entries/sgv` without suffix or `Accept` answering Nightscout's **tab-separated** format
  (`v1-entries-020`, `v1-entries-021`), default 10 records.
- `GET /api/v1/status.json` containing the string `nightscout`. Pinned Nightscout's `name` is `"nightscout"`
  (`v1-status-011`), so t1scout must keep that value.
- `api-secret` SHA-1 of the secret, or of an access token.

## Unknowns

| ID | Question | Why it matters |
|---|---|---|
| U-nightwear-1 | Is NightWear still installable on current Wear OS versions (it uses the deprecated `android.support.wearable` complication API, `BGS:6`)? | Its last commit is from 2022; weight it accordingly. |
