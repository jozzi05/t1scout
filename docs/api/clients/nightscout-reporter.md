# Client survey: Nightscout Reporter

How Nightscout Reporter talks to Nightscout: what it reads, what it writes, how it authenticates and how it reacts to
errors. Summary and comparison with other clients: [README.md](README.md).

## Source

| | |
|---|---|
| Repository | `zreptil/nightscout-reporter-angular` (branch `master`) |
| Commit | `c21559a1fa20eb0ff24300f8b2a64563ee200136` (`c21559a`, committed 2026-10-22) |
| Read on | 2026-12-12 |

The older AngularDart repository `zreptil/nightscout-reporter` says in its README that it is no longer maintained
and points to the Angular version above, so only the Angular version was read.

Citations are `path:line` in that commit, with these abbreviations:

| Short | Path |
|---|---|
| `NSS` | `src/app/_services/nightscout.service.ts` (report data loading) |
| `DS` | `src/app/_services/data.service.ts` (HTTP helper, current-glucose display) |
| `URL` | `src/app/_model/nightscout/url-data.ts` (URL and token handling) |
| `LLU` | `src/app/_services/libre-link-up.service.ts` (optional LibreLinkUp → Nightscout upload) |
| `GD` | `src/app/_model/globals-data.ts` |

Nightscout Reporter is a **browser app** (also hosted by its author) that builds PDF reports for doctors from a
Nightscout site's history. It is a **read-only v1 client**: it reads entries, treatments, devicestatus, profiles,
status and activity, one day at a time. It has a small "watch" view that shows the current reading. An optional
feature copies LibreLinkUp readings **into** Nightscout (the only write). It uses neither v3 nor socket.io.

## Configuration and base URL

- Per user: one or more Nightscout URLs, each valid from a start date, plus an optional **access token** and an
  optional API secret (only used by the LibreLinkUp upload) (`URL:6-35`, `src/app/_model/nightscout/user-data.ts:176-180`).
- Request URL: base URL + `/` + `api/v1/` (unless the URL already ends in `/api/v1/`) + command, **keeping any
  sub-path**. With a token set, `?token=<token>&` comes first, then the query (`URL:103-135`). The token is not
  URL-encoded.
- Because it runs in a browser on another origin, **Nightscout must send CORS headers**. The app tells users that
  `ENABLE` must contain `cors` (`GD:399`). Pinned Nightscout sends them only when the `cors` feature is enabled
  (`v1-query-004`, `lib/server/app.js:210-223`).

## Authentication

| What | How | Source |
|---|---|---|
| All reads | `?token=<access token>` query parameter; nothing when no token is set | `URL:124-128` |
| LibreLinkUp upload | `api-secret: <SHA-1 hex of the entered API secret>` | `LLU:82-88`, `LLU:111-113` |

No other header is set on reads (`DS:190-221`), so reads are "simple" CORS requests without a preflight. The
upload is not sent to Nightscout directly; see R14.

## Endpoints

All paths are under `/api/v1/`. "Day" means one request per day of the report period; `<beg>`/`<end>` are that
day's bounds (local midnight to 23:59:59.999, shifted by the profile's time zone for treatments and devicestatus).

| # | Purpose | Request | When | Source |
|---|---|---|---|---|
| R1 | reachability, settings | `GET status.json` | before each report, per user; watch view | `NSS:172`, `NSS:226-235`, `DS:769-778` |
| R2 | profiles | `GET profile.json?count=<n>`, `n` = 1 000 000, retried with 2000, 1000, 500, 250, 100, 50, 10 while the answer is empty or fails (10 s timeout) | before each report | `NSS:251-259`, `GD:444-446` |
| R3 | profile switches | `GET treatments.json?find[created_at][$gte]=<Jan 1 of the previous year>&find[eventType]=Profile Switch` (+ `find[profilePlugin][$ne]=…LocalProfilePlugin&count=10000` with the "AAPS 3.0 fix" option) | before each report | `NSS:295-304` |
| R4 | HbA1c notes | `GET treatments.json?find[created_at][$gte]=<Jan 1, 15 years back>&find[eventType]=Note&count=10000` | before each report | `NSS:413-417` |
| R5 | glucose | `GET entries.json?find[date][$gte]=<ms>&find[date][$lte]=<ms>&count=100000` | day | `NSS:513-518` |
| R6 | last temp basal before the period | `GET treatments.json?find[created_at][$lt]=<ISO>&find[created_at][$gt]=<ISO − 1 day>&count=100&find[eventType][$eq]=Temp%20Basal'` | first day only | `NSS:547-555` |
| R7 | treatments | `GET treatments.json?find[created_at][$gte]=<ISO>&find[created_at][$lte]=<ISO>&count=100000` | day | `NSS:567-573` |
| R8 | device status | `GET devicestatus.json?find[created_at][$gte]=<ISO>&find[created_at][$lte]=<ISO>&count=100000` | day | `NSS:655-661` |
| R9 | activity | `GET activity.json?find[created_at][$gte]=<ISO>&find[created_at][$lte]=<ISO>&count=100000` | day | `NSS:669-675` |
| R10 | find first/last day with data | `GET entries.json?find[date][$lte]=<ms>&count=2`, then `find[date][$gte]=<ms>&count=2`, as a binary search | settings: "calculate period" | `src/app/components/settings/settings.component.ts:271-274`, `:312-315` |
| R11 | watch: current reading | `GET entries.json?count=20` | watch view | `DS:780-783` |
| R12 | watch: care ages | `GET treatments.json?find[created_at][$lte]=<now>&find[created_at][$gte]=<now − 1 month>&find[eventType][$regex]=Change` | watch view | `DS:849-859` |
| R13 | LibreLinkUp: newest entry | `GET entries.json?count=1` (no `api-secret`, only `?token=`) | before each upload | `LLU:256-262` |
| R14 | LibreLinkUp: upload | `POST https://corg.zreptil.de/index.php?url=<Nightscout URL>/api/v1/entries[?token=…]` with `api-secret`; the author's CORS proxy forwards it | every LibreLinkUp cycle with new readings | `LLU:319-331` |

Notes on specific calls:

- **R6 never matches.** The query ends in a stray `'`, so the filter is `eventType` = `Temp Basal'` (`NSS:552`).
  Reporter then has no "last temp basal" from the previous day. t1scout must not "fix" this by trimming values.
- **R5 and R10 rely on numeric `find[date]`** (`v1-entries-006`); both bounds are set, so the 4-day default window
  does not apply (`v1-entries-004`).
- **Large counts:** `count` up to 1 000 000 (R2) and 100 000 (R5, R7–R9). They must be accepted as numbers
  (`v1-query-031`). R2's fallback to smaller counts exists because big profile collections time out
  (`NSS:267-269`). `/profile` ignores `find`, so Reporter loads all profiles and filters on its side
  (`v1-profile-001`; see the comment at `NSS:245-250`).
- **R9 `/api/v1/activity.json`** is specified in [v1/activity.md](../v1/activity.md) (v1-activity-001).
  Pinned Nightscout recorded **200**, a JSON array of the matching rows newest `created_at` first, with
  `content-type: application/json; charset=utf-8` and `Last-Modified` set to the newest returned
  `created_at` ([v1-activity-001](../v1/activity.md#get-activity)).
  A missing or failing answer is ignored (`NSS:675-693`).
- **R12 uses `$regex`** on `eventType` (allowed operator, `v1-query-041`).
- **R14 goes through a third-party proxy**, because pinned Nightscout's CORS `Access-Control-Allow-Headers` does not
  list `api-secret` (`lib/server/app.js:216`), so a browser cannot send it directly. Its other headers are literally
  named `userAgent` and `contentType` (`LLU:82-88`). Entries are `type: "sgv"`, `device:
  "nightscout-reporter-librelinkup"`, `dateString`, `date`, `sgv` (mg/dL) and, for the newest only, `direction`
  (`LLU:22`, `LLU:293-312`). The upload is possible only when LibreLinkUp credentials and an API secret are set
  (`GD:239-244`) and runs every `lluTimeout` minutes, 5 by default (`LLU:98-108`).

## Fields read

- Status (R1): `status` (`"401"` stops the report), `name`, `version`, `serverTime`, `serverTimeEpoch`,
  `settings` (units, thresholds, alarm and display settings, `authDefaultRoles`, `enable`) and `extendedSettings`
  (care-age plugins `iage`, `cage`, `bage`, `sage`) (`src/app/_model/nightscout/status-data.ts:31-47`,
  `src/app/_model/nightscout/settings-data.ts:65-120`, `DS:843-848`).
- Treatments: every treatment with `enteredBy: "sync"` is skipped. Consecutive duplicates are merged (`NSS:607-615`).
  Profile switches use `profile`, `profileJson`, `originalProfileName`, `percentage`, `duration`, `timeshift`,
  `created_at` (`NSS:365-404`). HbA1c values are parsed from `notes` with `/a1c.*?(\d+(?:[.,]\d+)?)/i` (`NSS:418-425`).
- Entries: `date`, `sgv`, `mbg`, `device` (`NSS:522-540`). The watch view (R11) expects exactly 20 records and shows
  nothing otherwise (`DS:785-794`).

## Scheduling

- Reports: on demand. A report over *N* days costs about 5 × *N* + 4 requests per user (R1–R9).
- Watch view: refreshed on a timer aligned to the minute, 60 s by default (`DS:748-756`, `DS:892-905`).

## Error handling

- Every request has a timeout: 7 s by default, 10 s for URLs built by `apiUrl` (`DS:195`,
  `src/app/_model/nightscout/user-data.ts:168-171`). On timeout or error the result is treated as "no data"
  (`DS:222-240`).
- An unreachable status (R1) stops the report with a hint to check settings (`NSS:204-213`).

## What t1scout must provide for Nightscout Reporter

- CORS on every v1 GET when enabled, matching `v1-query-004`, and `?token=` auth on all reads.
- `status.json` with `settings`, `extendedSettings` (care-age plugins) and `status`.
- `entries.json`, `treatments.json`, `devicestatus.json` with two-sided date filters and very large `count`;
  `profile.json` with `count` up to 1 000 000; `$regex`, `$ne` and `$eq` operators; exact string matching (R6).
- `GET /api/v1/activity.json` answering a JSON array (even if empty).
- `POST /api/v1/entries` with SHA-1 `api-secret` for the LibreLinkUp upload (arrives via a proxy).

## Unknowns

| ID | Question | Why it matters |
|---|---|---|
| U-reporter-2 | Does pinned Nightscout answer `profile.json?count=1000000` within 10 s on a large profile collection, or is the fallback ladder the usual path? | Decides whether t1scout needs a fast path for huge `count` on `/profile`. |
| U-reporter-3 | Which headers does the author's proxy (`corg.zreptil.de`) forward to Nightscout: `api-secret`, and the odd `userAgent`/`contentType`? | Decides what the R14 upload looks like when it reaches t1scout. |
| U-reporter-4 | Which `Accept` header does the browser send on reads (Angular's default)? All read paths use `.json`, so this only matters for error bodies. | Low; confirm with a captured request. |
