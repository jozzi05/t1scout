# Client survey: Juggluco

How Juggluco talks to Nightscout: what it sends, how it authenticates and how it reacts to errors.
Summary and comparison with other clients: [README.md](README.md).

## Source

| | |
|---|---|
| Repository | `j-kaltes/Juggluco` (branch `primary`) |
| Commit | `81f59687334771a44a6e348994f95f0065a671b5` (`81f5968`, committed 2026-11-15) |
| Read on | 2026-12-12 |

Citations are `path:line` in that commit, with these abbreviations:

| Short | Path |
|---|---|
| `NP` | `Common/src/main/java/tk/glucodata/NightPost.java` (all HTTP requests) |
| `UP` | `Common/src/main/cpp/net/watchserver/uploader.cpp` (entries upload, uploader thread) |
| `UT` | `Common/src/main/cpp/net/watchserver/uploadtreatment.cpp` (treatments upload) |
| `CM` | `Common/src/main/cpp/net/watchserver/common.cpp` (JSON writers, id formats) |

Juggluco is an **uploader only**: it writes CGM readings and its own "amounts" (insulin, carbs, notes) to
Nightscout. It never reads data from Nightscout and uses no socket.io. It has two modes, chosen by a "test V3"
checkbox (`NP:315`, `NP:424`): **v1 mode** (default) and **v3 mode**.

Out of scope: Juggluco also runs its own local web server that imitates parts of the Nightscout API for other apps
(`Common/src/main/cpp/net/watchserver/watchserver.cpp`, e.g. `devicestatus.json` at `:1463`). That is a server,
not a client, and is not surveyed here.

## Configuration

- Settings: Nightscout URL, secret, active, "send amounts", "test V3" (`NP:285-425`). Stored by
  `Common/src/main/cpp/settings/javasettings.cpp:1482-1511`.
- The URL is used **verbatim** as a prefix: request URLs are `<url>` + `/api/v1/entries` etc., with no trailing-slash
  handling (`UP:52-71`, `UT:24-36`). A URL ending in `/` gives `//api/...` (see U-juggluco-3).

## Authentication

| Mode | Header | Value | Source |
|---|---|---|---|
| v1 | `api-secret` | SHA-1 hex of the entered secret (computed in C++) | `UP:73-88`, `Common/src/main/cpp/net/watchserver/datestring.hpp:16-20`, `NP:241-242` |
| v3 | `Authorization` | `Bearer <jwt>`; the entered "secret" must be an **access token** | `UP:76-77`, `NP:243-244`, `NP:190-224` |

v3 token flow: `GET <url>/api/v2/authorization/request/<token>` (no auth header) → reads `token` and `exp`
(seconds) from the JSON answer; the JWT is reused until `exp` (`NP:190-211`). On a non-200 answer the
`Authorization` header is sent **empty** and the status message records the failure (`NP:212-216`). There is no
retry on 401.

## Endpoints

| # | Mode | Method | Path | Body | Success | Source |
|---|---|---|---|---|---|---|
| J1 | v1 | POST | `/api/v1/entries` | JSON **array** of up to 5000 `sgv` entries per sensor | **exactly 200** | `UP:67`, `UP:136-138`, `UP:267-346` (`UP:295-299` cap, `UP:323` check) |
| J2 | v1 | PUT | `/api/v1/treatments` | **one treatment object** | exactly 200 | `UP:69`, `UP:143-145`, `UT:94-111` |
| J3 | v1 | DELETE | `/api/v1/treatments/<_id>` | none | exactly 200 | `UT:44-55`, `NP:122-164` |
| J4 | v3 | POST | `/api/v3/entries` | **one entry object** per request | 200 or 201 | `UP:68`, `UP:139-141`, `UP:193-266` |
| J5 | v3 | POST | `/api/v3/treatments` | one treatment object | 200 or 201 | `UP:70`, `UP:146-148`, `UT:72-92` |
| J6 | v3 | DELETE | `/api/v3/treatments/<identifier>` | none | exactly 200 | `UT:57-67`, `NP:122-164` |
| J7 | v3 | GET | `/api/v2/authorization/request/<token>` | none | 200, reads `token`, `exp` | `NP:190-211` |

All requests send `Content-Type: application/json`; POST/PUT also send `Content-Length` (`NP:140`, `NP:245-246`).
Timeouts: connect 10 s, read 60 s (`NP:134-135`, `NP:237-238`).

### Treatment update pattern

For every amount that is new or changed since the last run, Juggluco **first sends DELETE (J3/J6) and then the
write (J2/J5)**; the DELETE result is ignored at that point (`UT:152-161`). Amounts deleted locally are deleted on
the server (`UT:126-136`). So t1scout sees a delete for ids that may not exist yet, and must answer it
successfully (v1 spec `v1-treatments-052`: unknown id → 200 with `deletedCount: 0`).

## Fields written

| Call | Fields | Source |
|---|---|---|
| J1 | `type: "sgv"`, `device` (sensor short name), `dateString` (local time with offset, `YYYY-MM-DDTHH:MM:SS.000+HH:MM`), `date` (ms), `sgv` (int mg/dL, calibrated if a calibration exists), `delta` (3 decimals), `direction`, `noise: 1`, `filtered`, `unfiltered` (both `sgv × 1000`), `rssi: 100` | `UP:155-171`, `Common/src/main/cpp/net/watchserver/datestring.hpp:5-12` |
| J4 | `app: "Juggluco"`, `device`, `date` (ms), `sgv`, `delta`, `direction`, `type: "sgv"`, `utcOffset: 0`, `identifier` (UUID-shaped, derived from sensor and reading number), **`_id`** (24 hex, v1-style id) | `CM:46-114` (client branch `CM:108-112`), id formats `CM:15-39` |
| J2 | `_id` (24 hex chars built from amount list and position), `date` (ms), `eventType: "<none>"`, `enteredBy: "Juggluco"`, `created_at` (UTC `…000Z`), then either `notes: "Long-Acting"`/`"Rapid-Acting"` + `insulin` + `insulinType` + `carbs: null`; or `carbs` + `insulin: null`; or `notes: "<label> <value>"` + `carbs: null` + `insulin: null` | `CM:161-211`, ids `CM:116-126` |
| J5 | `identifier` (UUID-shaped), `_id` (24 hex), `date` (ms), `utcOffset: 0`, `eventType: "<none>"`, `app: "Juggluco"`, `notes` as J2, then `insulin` + `insulinType`, or `carbs`, or `notes` only. No `created_at`. | `UT:175-221`, ids `CM:128-158` |

Explicit `null` values for `carbs`/`insulin` in J2 must be accepted (v1 spec `v1-treatments-025`: falsy values are
removed on write). `eventType` is the literal string `<none>`.

## Scheduling

- A background uploader thread wakes when new glucose data arrives (`wakestreamuploader`, called from
  `Common/src/main/cpp/g.cpp:1282-1284`) or on "send now" (`NP:307-308`, `UP:402-409`).
- Otherwise it waits: **5 h** after a successful run, **15 min** after a failure, **60 min** without network
  (`UP:355-400`, values at `UP:366`, `UP:388`, `UP:394`, `UP:398`).
- Only data from the last **30 days** is uploaded (`UP:190-191`, used at `UP:200-201`, `UT:114-115`).
- v1 sends a whole sensor's backlog in one POST; v3 sends one reading per request (`UP:221-251`).

## Error handling

- v1 entries: anything other than **200** (including 201) is a failure; the position is not advanced and the
  thread retries after 15 min (`UP:323-333`, `UP:387-389`). t1scout must answer 200 to `POST /api/v1/entries`,
  as Nightscout does.
- v3 entries: failure on anything but 200/201; resumes from the last accepted reading (`UP:239-251`).
- Treatments: write failure stops the run and retries after 15 min (`UT:157-159`, `UP:392-396`).
- Response bodies are only logged (`NP:253-262`).

## What t1scout must provide for Juggluco

- v1: `POST /api/v1/entries` (array, answers 200), `PUT /api/v1/treatments` (single-object upsert by 24-hex `_id`,
  answers 200), `DELETE /api/v1/treatments/<_id>` (answers 200 also for unknown ids). `api-secret` SHA-1 auth.
- v3 (opt-in "test V3"): `POST /api/v3/entries` and `/api/v3/treatments` with client-supplied `identifier`
  **and** `_id`, `DELETE /api/v3/treatments/<identifier>`, and the v2 token exchange.

## Unknowns

| ID | Question | Why it matters |
|---|---|---|
| U-juggluco-1 | How does pinned Nightscout v3 `POST` treat a client-supplied `_id` next to `identifier` (J4, J5)? Accepted, ignored or rejected? | Decides whether Juggluco's v3 mode works at all against Nightscout, and what t1scout must do. |
| U-juggluco-2 | Does v3 `POST` with an existing `identifier` deduplicate (answer 200 with `isDeduplication`) or fail? Juggluco re-sends after DELETE, so normally the document is gone, but the DELETE result is ignored. | Affects retries after partial failures. |
| U-juggluco-3 | Does Nightscout answer requests with a doubled slash (`//api/v1/entries`) when the URL setting ends in `/`? | If Nightscout tolerates it, users may rely on it. |
| U-juggluco-4 | Is "test V3" used in practice? The label says "test". | If not, v3 support for Juggluco is low priority. |
| U-juggluco-5 | In v3 mode, what does Juggluco do when the token exchange fails? The code sends an empty `Authorization` header; Nightscout then answers 401 (`lib/api3/security.js:28-31` at v15.0.9), which is treated as an upload failure. Confirm no other fallback exists. | Error path for misconfigured tokens. |
