# Client survey: ZightScout (Amazfit / Zepp OS)

How the ZightScout Zepp OS app talks to Nightscout. Summary and comparison with other clients:
[README.md](README.md).

## Source

| | |
|---|---|
| Repository | `marcioamaro/ZightScout` (branch `main`) |
| Commit | `11e65e17d76b45b33d2d66dda9f7995276f622ba` (`11e65e1`, committed 2026-12-02) |
| Read on | 2026-12-20 |

Citations are `path:line` in that commit, with these abbreviations:

| Short | Path |
|---|---|
| `AS` | `app-side/index.js` (phone side service: HTTP) |
| `SS` | `shared/settings.js` (settings) |

ZightScout ("ZightScout3+", `app.json`) is a Zepp OS 3.0+ app for Amazfit watches. Its **side service** in the Zepp
phone app does the HTTP calls. Nightscout's watch page lists it as "a Zepp OS 3.0+ app reading glucose directly from
your Nightscout site" (`https://nightscout.github.io/nightscout/wearable/`, read 2026-12-20). The repository is new
(0 stars on 2026-12-20). Towards Nightscout it is a **follower of API v1**, and it makes **one write** when the
user checks a token. No `/pebble`, v2, v3 or socket.io use.

## Configuration and base URL

- Settings: Nightscout URL (a `?token=` in it is moved into the token field) and an optional access token
  (`AS:147-170`, `SS:286-290`). Trailing `/` removed; `https://` added if missing; any `http://` is rewritten to
  `https://` (`AS:164-167`, `AS:799`). A sub-path is kept.

## Authentication

With a token set, **every request carries it three ways at once** (`AS:59-62`, `AS:137-145`):

| How | Source |
|---|---|
| `?token=<token>` | `AS:59-62` |
| `api-secret: <SHA-1 hex of the token>` (or the value itself if it already is 40 hex characters) | `AS:137-142` |
| `Authorization: Bearer <token>` (the **raw** token, not a JWT) | `AS:143` |

Against pinned Nightscout this works only through the fallback: the Bearer value takes precedence over `?token=`
(`auth-v1-002`, `auth-v1-003`), fails JWT verification, and then the `api-secret` value is looked up as a token
(`lib/authorization/index.js:191-206`). t1scout must keep that order: **a Bearer value that is not a valid JWT must
not reject the request while another credential on it resolves** (U-zightscout-1).

## Endpoints

| # | Purpose | Request | When | Source |
|---|---|---|---|---|
| Z1 | readings | `GET /api/v1/entries.json?count=144&_=<ms>` (foreground) or `count=2` (background) | each refresh | `AS:39`, `AS:43`, `AS:463-492` |
| Z2 | site units | `GET /api/v1/status` (**no suffix**) → `settings.units` | first foreground refresh, then cached | `AS:41`, `AS:465-482` |
| Z3 | settings check | `GET /api/v1/status` + `GET /api/v1/entries.json?count=1&_=<ms>` | when the URL is saved | `AS:547-567` |
| Z4 | token check | `POST /api/v1/treatments.json` with `[{"eventType":"Note","notes":"verify"}]` | when a token is saved | `AS:617-660`, `AS:417` |

- Requests carry `Content-Type: application/json`, not `Accept` (`AS:470-471`, `AS:486-487`).
- **Z2 gets HTML from pinned Nightscout:** `/api/v1/status` without suffix or `Accept: application/json` answers
  `<h1>STATUS OK</h1>` (`v1-status-001`). ZightScout accepts that as a successful check (`AS:569-572`), but then
  finds no `settings.units` and falls back to its own unit setting (`AS:476-479`, `AS:593`).
- **Z4 writes a real treatment.** A 2xx means "write token (admin)", 401/403 means "read-only token (safe)"
  (`AS:642-660`). With a write-capable token, every token check leaves a `Note` treatment with text `verify` on the
  site. On t1scout it also records an audit entry.
- `_=<ms>` is a cache buster; pinned Nightscout ignores unknown query keys.

## Fields read

Entries (Z1): `date` (or `dateString`), `sgv`, `direction` (many spellings mapped) (`AS:670-700`). The delta is
computed from the two newest readings (`AS:678-684`).

## Units

From Z2 when JSON is returned, else the app's unit setting (`AS:476-479`). Values are read as mg/dL.

## Scheduling

Background refresh every **5 minutes** by default; 0 (off), 5, 10, 30 or 60 minutes configurable (`SS:40`, `SS:50`,
`AS:294-311`). The watch-side service retries on its own schedule (`app-service/index.js:32`, `:490`).

## Error handling

401/403 → "auth error", 429 → "rate limited", 5xx → "server down", others → "network" (`AS:64-69`).

## What t1scout must provide for ZightScout

- `GET /api/v1/entries.json` with `count` and an unknown `_` key; `?token=` auth.
- Auth tolerant of a non-JWT Bearer when `?token=` or `api-secret` resolves (see above).
- `GET /api/v1/status` without suffix: either Nightscout's HTML (units then come from the app) or JSON with
  `settings.units`.
- `POST /api/v1/treatments.json` accepting a one-item array; 401 for a read-only token.

## Unknowns

| ID | Question | Why it matters |
|---|---|---|
| U-zightscout-1 | Confirm with a case that pinned Nightscout serves a v1 read with `Authorization: Bearer <raw token>` + `api-secret: <SHA-1 of the token>` + `?token=<token>`, and whether it logs a failed-auth notice or adds throttling delay for it. | Every ZightScout request looks like this. |
| U-zightscout-2 | Does the Zepp OS `fetch` send an `Accept` header by default? | Decides whether Z2 gets HTML or JSON from Nightscout. |
