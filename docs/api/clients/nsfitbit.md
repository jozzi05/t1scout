# Client survey: nsfitbit (Fitbit)

How the nsfitbit Fitbit watch face talks to Nightscout: what it reads, how it authenticates and how it reacts to
errors. Summary and comparison with other clients: [README.md](README.md).

## Source

| | |
|---|---|
| Repository | `sulkaharo/nsfitbit` (branch `master`) |
| Commit | `fb87785c1bf9c53f09c184cde21c02584b4156ff` (`fb87785`, committed 2024-10-06) |
| Read on | 2026-12-20 |

Citations are `path:line` in that commit, with these abbreviations:

| Short | Path |
|---|---|
| `CI` | `companion/index.js` (HTTP, polling, fields read) |
| `CS` | `companion/settings.js` (URLs, units) |

nsfitbit is a Fitbit watch face by a Nightscout maintainer (18 stars, 10 forks on 2026-12-20). As with every Fitbit
face, a **companion** script in the Fitbit phone app does the HTTP calls. Towards Nightscout it is a **read-only
follower** of API v1 plus **`/api/v2/properties`**. It builds a `/pebble` URL but never requests it: the only other
uses of `pebbleURL` are its assignment and its removal before settings go to the watch (`CS:77`, `CS:141`,
`CI:311`). No v3 or socket.io use was found.

## Configuration and base URL

- Settings: Nightscout URL and one field labelled "API SECRET or access token (if you've enabled this)"
  (`settings/index.jsx:15-18`, `CS:71`).
- **Only the host is kept:** the URL is parsed and rebuilt as `https://<host>` + endpoint, so a **port and any
  sub-path are dropped** and `https` is forced (`CS:146-151`, `CS:163-173`).
- An empty URL switches to xDrip+'s local web server on the phone (`CS:90-101`, `CS:133-143`).

## Authentication

| How | Source |
|---|---|
| `api-secret: <the field's value, as typed>` on every Nightscout request when the field is set (**not hashed**; it is SHA-1 hashed only for xDrip+'s local server) | `CI:32-46` |

Against pinned Nightscout this works when the field holds an **access token**: an `api-secret` value that is not the
secret's digest is looked up as a token, either raw (by the digest suffix after the last `-`) or as the token's
SHA-1 (`lib/authorization/index.js:200-206`, `lib/authorization/storage.js:368-397`). The **plain API secret does
not work**: only its SHA-1 or SHA-512 digest is accepted (auth-secret-006). A wrong value gets no permissions at
all, even on a world-readable site (auth-perm-004).

## Endpoints

| # | Purpose | Request | When | Source |
|---|---|---|---|---|
| F1 | readings | `GET /api/v1/entries.json?count=48` | each cloud fetch | `CS:135`, `CS:154`, `CI:48-64` |
| F2 | treatments (boluses, carbs, temp basals) | `GET /api/v1/treatments.json?count=120` | each cloud fetch | `CS:156`, `CI:184-231` |
| F3 | basal profile | `GET /api/v1/profile.json?count=1` | each cloud fetch | `CS:158`, `CI:285` |
| F4 | IOB, COB, bolus estimate, loop and OpenAPS state | `GET /api/v2/properties` | each cloud fetch | `CS:160`, `CI:233-245`, `CI:286` |

- F1–F4 run in parallel (`CI:283-288`). F2 has no date filter, so pinned Nightscout applies its default 4-day window
  (`v1-query-060`).
- If F1 fails, the companion falls back to xDrip+'s local server on the phone (`CI:55-61`).

## Fields read

- Entries (F1): `sgv`, `date`, `direction`, `noise`, `type` (`mbg` dropped) (`CI:71-96`).
- Treatments (F2): `eventType` (`Temp Basal` kept whole), `carbs`, `insulin`, `created_at` (`CI:199-230`).
- Profile (F3): `basal`, or `store[defaultProfile].basal` (`companion/dataprocessing.js:3-8`).
- Properties (F4), every key optional, each checked before use (`CI:410-461`): `iob.iob`, `iob.mills`, `cob.cob`,
  `bwp.bolusEstimate`, `loop.lastLoop.{timestamp, cob.cob, iob.iob, recommendedBolus, predicted.values,
  predicted.startDate}`, and when there is no Loop data `openaps.lastPredBGs`,
  `openaps.lastSuggested|lastEnacted.{moment, COB, insulinReq, reservoir}`.

## Units

A user setting chooses mg/dL or mmol/L; thresholds are entered in mg/dL and converted (`CS:57-68`, `CS:118-119`).
Values from Nightscout are read as mg/dL (entries store `sgv` in mg/dL).

## Scheduling

- A 60-second timer runs on the phone (`CI:471-485`), but it goes to Nightscout only when the newest reading is
  at least ~2 minutes old and the last fetch was at least ~1 minute ago (`CI:254-280`). In practice: about once per
  minute after a reading is due.

## Error handling

- Non-2xx on F2–F4 is logged and that part is left out; cached values from the last success are reused
  (`CI:192-195`, `CI:238-241`, `CI:291-299`).

## What t1scout must provide for nsfitbit

- At the host root: `GET /api/v1/entries.json?count=48`, `GET /api/v1/treatments.json?count=120`,
  `GET /api/v1/profile.json?count=1`, `GET /api/v2/properties`.
- `api-secret` carrying a **raw access token** (as for xDrip4iOS's credential check).

## Unknowns

| ID | Question | Why it matters |
|---|---|---|
| U-nsfitbit-1 | Is nsfitbit the face published as "Nightscout Monitor" in the Fitbit gallery, which Nightscout's watch page lists? | Decides how widely it is installed; the repository README does not say. |
| U-nsfitbit-2 | Does pinned Nightscout return `iob.iob`, `iob.mills`, `cob.cob` and `bwp.bolusEstimate` in `/api/v2/properties` with the default plugins? | Defines the minimum `properties` keys t1scout needs. |
