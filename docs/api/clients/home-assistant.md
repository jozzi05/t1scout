# Client survey: Home Assistant

How Home Assistant's Nightscout integration talks to Nightscout: what it reads, how it authenticates and how it
reacts to errors. Summary and comparison with other clients: [README.md](README.md).

## Source

| | |
|---|---|
| Repository | `home-assistant/core` (branch `dev`), folder `homeassistant/components/nightscout` |
| Commit | `7b315217b22deb4396c637d1554c159b5a61e907` (`7b31521`, committed 2026-12-12) |
| Library | `py-nightscout` **1.2.2**, pinned by the integration (`homeassistant/components/nightscout/manifest.json:12`), read from the PyPI sdist `py_nightscout-1.2.2.tar.gz` (SHA-256 `5a3eb505c735212016eda5f978d8a748edceb6b0c4925b336e5bba5e2c1dfb61`, uploaded 2020-09-25) |
| Read on | 2026-12-12 |

The library's GitHub repository (`marciogranzotto/py-nightscout`, head `a4a8776`) is at version 1.3.3 and has no
1.2.2 tag; 1.3.x also forwards `api_secret` values starting with `token=` unhashed. Home Assistant installs 1.2.2,
so the PyPI release was read.

Citations are `path:line`, with these abbreviations:

| Short | Path |
|---|---|
| `CO` | `homeassistant/components/nightscout/coordinator.py` |
| `CF` | `homeassistant/components/nightscout/config_flow.py` |
| `SE` | `homeassistant/components/nightscout/sensor.py` |
| `API` | `py_nightscout/api.py` in py-nightscout 1.2.2 |
| `MOD` | `py_nightscout/models.py` in py-nightscout 1.2.2 |

Home Assistant is the most common home-automation platform; its Nightscout integration is linked from Nightscout's
own follower docs. It is a **read-only v1 follower**: it polls the latest glucose reading and the server status,
and exposes glucose, trend, delta and the alarm thresholds as sensors for automations. No writes, v2, v3 or
socket.io.

## Configuration and base URL

- Setup form: URL and an optional **API key** (`CF:27-32`). The URL is used with trailing `/` stripped, and paths are
  appended, so **sub-paths are kept** (`API:32`, `API:92-97`).
- Setup check: `GET status.json`; if `settings.authDefaultRoles` is `status-only`, also `GET entries/sgv.json` to
  test the key. An HTTP error status → "invalid auth", a network error → "cannot connect" (`CF:33-39`). The entry's
  title is the status `name` (`CF:42`); the device shows `name` and `version`
  (`homeassistant/components/nightscout/__init__.py:46-47`).

## Authentication

`api-secret: <SHA-1 hex of the API key>` on every request when a key is set, plus `Accept` and `Content-Type:
application/json` (`API:38-42`). A user who enters an **access token** therefore sends its SHA-1, which pinned
Nightscout accepts (`auth-secret-010`, `auth-token-005`). There is no `?token=` support in 1.2.2.

## Endpoints

| # | Purpose | Request | When | Source |
|---|---|---|---|---|
| H1 | latest reading | `GET /api/v1/entries/sgv.json` (no query); first element used | every **1 min** | `API:44-55`, `CO:20`, `CO:57-67` |
| H2 | status and thresholds | `GET /api/v1/status.json` | every **1 h**, and at setup | `API:57-64`, `CO:21`, `CO:92-95` |

The library also has `treatments.json` and `profile.json` readers (`API:66-90`), which the integration does not
call. H1 relies on Nightscout's defaults: newest first, 10 readings, last 4 days (`v1-query-030`, `v1-entries-004`).
Without a reading in 4 days the sensor is empty (`CO:67`).

## Fields read

- Entries (H1): `sgv` (shown as an integer mg/dL), `direction` (trend sensor and icon), `delta`, `date`, and
  `dateString`, which replaces `date` when present (`SE:79-94`, `SE:191-216`, `MOD:54-82`). **`delta` is only
  present if the uploader stored it** (for example GlucoDataHandler, see [glucodatahandler.md](glucodatahandler.md));
  pinned Nightscout does not compute it for entries.
- Status (H2): `name`, `version`, `settings.authDefaultRoles`, `settings.thresholds.{bgHigh, bgTargetTop,
  bgTargetBottom, bgLow}` (`MOD:41-51`, `SE:98-134`). The integration labels thresholds as **mg/dL on every site**
  (`SE:98`). That matches pinned Nightscout, which converts mmol/L thresholds to mg/dL in `settings`
  (`lib/settings.js:283-300`).

## Error handling

Any HTTP error status (`raise_for_status`) or network error marks the update as failed; Home Assistant retries at the
next interval (`API:97`, `CO:60-66`, `CO:94-100`). No special handling of 401.

## What t1scout must provide for Home Assistant

- `GET /api/v1/entries/sgv.json` without parameters, newest first, with `sgv`, `direction`, `date`, `dateString`,
  and a stored `delta` passed through.
- `GET /api/v1/status.json` with `name`, `version`, `settings.authDefaultRoles` and `settings.thresholds` in
  **mg/dL**, also on mmol/L sites.
- `api-secret` as SHA-1 of the API secret or of an access token.

## Unknowns

| ID | Question | Why it matters |
|---|---|---|
| U-ha-1 | Which value does pinned Nightscout put in `settings.authDefaultRoles` (`readable`, `denied`, `status-only`, or a list)? The integration only special-cases the exact string `status-only`. | Decides whether setup validates the key on sites that deny anonymous reads. |
