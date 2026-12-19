# Client survey: nightscout-librelink-up

How nightscout-librelink-up talks to Nightscout: what it reads, what it writes, how it authenticates and how it
reacts to errors. Summary and comparison with other clients: [README.md](README.md).

## Source

| | |
|---|---|
| Repository | `timoschlueter/nightscout-librelink-up` (branch `main`) |
| Commit | `bff2317f5cc0db4a1a40971bbf601c87ab0e856d` (`bff2317`, committed 2026-03-04) |
| Read on | 2026-12-12 |

Citations are `path:line` in that commit, with these abbreviations:

| Short | Path |
|---|---|
| `V1` | `src/nightscout/apiv1.ts` |
| `V3` | `src/nightscout/apiv3.ts` |
| `CFG` | `src/config.ts` |
| `IDX` | `src/index.ts` |

nightscout-librelink-up is a small **server-side uploader** (Node.js, usually run in Docker or on a PaaS). It fetches
readings of a FreeStyle Libre user from Abbott's LibreLinkUp follower service and writes them to Nightscout as
`sgv` entries. It is the common way to get Libre 2/3 data into Nightscout without a phone uploader. It talks to
Nightscout through **API v1 by default**, or **API v3** when `NIGHTSCOUT_API_V3=true` (`CFG:66`). It reads only
the newest entry and writes only entries.

## Configuration and base URL

- Environment: `NIGHTSCOUT_URL` is a **host name without scheme**; `https://` is prefixed, or `http://` with
  `NIGHTSCOUT_DISABLE_HTTPS=true` (`CFG:53-55`). `NIGHTSCOUT_API_TOKEN` is the credential (`CFG:58`). Device name
  defaults to `nightscout-librelink-up` (v1) or `freestyle-libre` (v3), `app` to
  `librelinkup-to-nightscout-script` (`CFG:68-72`).
- Paths are resolved with `new URL("/api/…", base)`, which **drops any sub-path** of the configured URL (`V1:24`,
  `V1:38`, `V3:38-41`, `V3:60-63`, `V3:83`).
- Every request sends `User-Agent: FreeStyle LibreLink Up NightScout Uploader` and `Content-Type: application/json`
  (`V1:15-19`, `V3:18-22`).

## Authentication

| Mode | How | Source |
|---|---|---|
| v1 | `api-secret: <NIGHTSCOUT_API_TOKEN>`, sent **as configured, without hashing** | `V1:15-17` |
| v3 | `GET /api/v2/authorization/request/<NIGHTSCOUT_API_TOKEN>` → `token`, sent as `Authorization: Bearer <jwt>`. A **new JWT is requested before every** read and every upload batch. | `V3:35-56`, `V3:59`, `V3:82` |

The README tells users to set `NIGHTSCOUT_API_TOKEN` to the **SHA-1 hex of an access token** (README.md:31, :88).
Pinned Nightscout accepts that in both places: in `api-secret` (`auth-secret-010`) and as the path value of the token
exchange, because a SHA-1 of the token is a prefix of the subject's `accessTokenDigest` (`auth-token-005`,
`lib/authorization/storage.js:377-387`). A plain access token or the SHA-1 of `API_SECRET` also works in v1 mode
(`auth-secret-010`, `auth-secret-006`).

## Endpoints

| # | Mode | Request | When | Source |
|---|---|---|---|---|
| L1 | v1 | `GET /api/v1/entries?count=1` (no suffix); last array element used | each cycle, unless `ALL_DATA=true` | `V1:23-35`, `IDX:300` |
| L2 | v1 | `POST /api/v1/entries`, array of new readings | each cycle with readings newer than L1 | `V1:37-55`, `IDX:325-340` |
| L3 | v3 | `GET /api/v2/authorization/request/<token>` with `Accept: application/json` | before L4 and before L5 | `V3:35-56` |
| L4 | v3 | `GET /api/v3/entries?limit=1&sort$desc=date`; `result` array, last element | each cycle, unless `ALL_DATA=true` | `V3:58-79` |
| L5 | v3 | `POST /api/v3/entries`, **one request per reading**, all sent in parallel | each cycle with new readings | `V3:81-118` |

Notes on specific calls:

- **L1 has no `.json` suffix.** The response is used as a JSON array, so Nightscout must pick JSON from axios's
  `Accept` header (U-llu-1, `v1-entries-020`).
- **L1 has no date constraint,** so pinned Nightscout only looks at the last 4 days (`v1-entries-004`). Without an
  entry in that time, `lastEntry` is `null` and the whole LibreLinkUp history (about 12 h) is uploaded again.
  Nightscout deduplicates on `sysTime` + `type` (`v1-entries-052`).
- **L4 on an empty site fails:** an empty `result` throws, so v3 mode never uploads the first reading unless
  `ALL_DATA=true` (`V3:73-77`).
- The "newer than" check compares a `Date` with the stored `date` number (`IDX:302`, `IDX:314`), so `date` must be
  returned as epoch milliseconds.

## Fields written

| Mode | Fields | Source |
|---|---|---|
| v1 | `type: "sgv"`, `sgv` (mg/dL), `direction` (newest reading only; one of the five Libre trend names or `NOT COMPUTABLE`), `device`, `date` (ms), `dateString` (ISO) | `V1:39-46`, `IDX:302-321`, `src/nightscout/interface.ts:25-32`, `src/helpers/helpers.ts:21` |
| v3 | `type`, `sgv`, `direction`, `device`, `date` (ms), `app`. No `identifier`, no `utcOffset`: pinned Nightscout computes the identifier and offset (`v3-common-052`, `v3-common-060`) | `V3:89-96` |

## Scheduling

A `node-cron` job every `LINK_UP_TIME_INTERVAL` minutes, 5 by default (`IDX:109-111`, `CFG:74`), or one run with
`SINGLE_SHOT=true` (`CFG:64`).

## Error handling

- v1: any status other than 200 throws (`V1:27-29`, `V1:50-52`); v3: the upload throws unless **every** response is
  **201** (`V3:110-116`). A deduplicated v3 create answers **200** in pinned Nightscout (`v3-doc-024`), so re-sending
  a stored reading is logged as a failure. Errors are only logged; the next cron run tries again (`IDX:336-339`).
- A failed JWT request is logged and an empty token is used, which then fails with "No jwtToken found" (`V3:28-33`,
  `V3:52-55`).

## What t1scout must provide for nightscout-librelink-up

- v1: `GET /api/v1/entries?count=1` answering JSON to axios's default `Accept`; `POST /api/v1/entries` answering
  **200**; `api-secret` accepting a SHA-1 of an access token, a raw token, or SHA-1 of the API secret.
- v3: token exchange accepting the SHA-1 of a token in the path; `GET /api/v3/entries` with `limit` and
  `sort$desc`; `POST /api/v3/entries` answering **201** for new readings, filling `identifier` and `utcOffset`.
- Nightscout at the host root (sub-paths are dropped).

## Unknowns

| ID | Question | Why it matters |
|---|---|---|
| U-llu-1 | Which `Accept` does axios `~1.13` send by default (`application/json, text/plain, */*`?), and does pinned Nightscout then answer `GET /api/v1/entries` with JSON or TSV? | With TSV, `lastEntry` is a string and every cycle re-uploads the whole history. |
| U-llu-2 | How does pinned Nightscout answer 12 h of parallel single-entry v3 POSTs: all 201, or some 200 or 5xx on races? | Decides whether t1scout needs to serialise or tolerate concurrent creates. |
