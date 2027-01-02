# Client survey

Which parts of the Nightscout API real clients use, read from their current source code. This decides which API
surface t1scout implements first, and what must behave exactly like Nightscout.

One file per client. Each file pins the repository commit it was read at and cites `path:line` in that commit for
every finding. What the source does not answer is listed under **Unknowns** (`U-<client>-<n>`), not guessed; each
unknown is to be settled by a compatibility case against the pinned Nightscout.

Nightscout behaviour referenced here (for example "answers 401 on an empty Bearer token") cites the pinned
reference `nightscout/cgm-remote-monitor` **v15.0.9**, commit `c6a0d8ed65637bc90d3090e6e7a0f752041c57fd`.
IDs like `v1-treatments-052` refer to the v1 endpoint spec in `docs/api/v1/` (issue #14).

## Summary

| Client | Source read | API versions | Auth | Writes | Reads | Realtime | Polling | Details |
|---|---|---|---|---|---|---|---|---|
| xDrip+ | `NightscoutFoundation/xDrip` @ `e02fd01` | v1 | `api-secret` (SHA-1 of the URL user-info) | entries (array: `sgv`, `mbg`, `cal`), devicestatus, treatments (PUT upsert, DELETE), activity (engineering mode) | `status.json`; follower: `entries.json`, `treatments`, `devicestatus.json`; uploader: `treatments` (optional) | none | upload per new reading (queue); follower: after each expected reading (5 min + 10 s grace) | [xdrip.md](xdrip.md) |
| AAPS | `nightscout/AndroidAPS` @ `9c8787b` | v3 data, v2 authorization | access token → JWT via `/api/v2/authorization/request/<token>`, `Authorization: Bearer` | entries, treatments, devicestatus, profile, food (create only), settings; v2 roles/subjects (client control) | `status`, `lastModified`, search and `history` on all six v3 collections | socket.io `/storage` (`subscribe`, `create`/`update`/`delete`) and `/alarm` | none while the socket is up; else every 5 min (1 min when data is stale) | [aaps.md](aaps.md) |
| Juggluco | `j-kaltes/Juggluco` @ `81f5968` | v1 (default); v3 opt-in ("test V3") | v1: `api-secret` SHA-1; v3: access token → JWT | entries, treatments (delete + write per change) | none | none | on new reading; else every 5 h (15 min after failure) | [juggluco.md](juggluco.md) |
| Loop | `LoopKit/Loop` @ `70b68bf`, `LoopKit/NightscoutService` @ `0027693`, `LoopKit/NightscoutKit` @ `ece8646` | v1 | `api-secret` (SHA-1 of the entered secret; an access token works too) | entries (array), treatments (POST array, PUT, DELETE by 24-hex id or UUID), devicestatus (array), profile (array, with `loopSettings`) | `experiments/test` (credential check); `profile/current` (onboarding import) | none (remote commands arrive as Apple push, sent by Nightscout's server) | upload per new reading, loop cycle or change | [loop.md](loop.md) |
| Trio | `nightscout/Trio` @ `0b29cd5` | v1 | `api-secret` (SHA-1; an access token works too) | entries, treatments, devicestatus (single object), profile (single object); DELETE treatments and entries **by `find` query** | `treatments.json` (carbs, temp targets, other uploaders excluded), `entries/sgv.json` (Nightscout as CGM source), `profile.json?count=1` (import) | none | uploads on change; reads every 1 min | [trio.md](trio.md) |
| Nightguard | `nightscout/nightguard` @ `b98f4c7` | v3 with v1 fallback; v2 token exchange and `properties` | access token: v3 JWT via `/api/v2/authorization/request/token=<token>`; v1 and v2 `?token=` | treatments (temp target, carbs, site/sensor/battery change; v3 POST or v1 POST) | v3 `version`, `entries` and `treatments` search; v1 `entries.json`, `treatments`, `devicestatus.json`, `status.json`, `profile.json`; v2 `properties` | none | 30 s timer, fetches when the newest reading is > 5 min old (1 min optional) | [nightguard.md](nightguard.md) |
| xDrip4iOS | `JohanDegraeve/xdripswift` @ `72aa309` | v1 | `api-secret` SHA-1 and/or `?token=` (raw token in `api-secret` for the credential check) | entries (`sgv`, `cal`, `mbg`; DELETE by `find`, `$in` up to 50), treatments (POST, PUT, DELETE by id; `eventTime`), devicestatus (uploader battery) | `treatments` and `profile`, `devicestatus` (no suffix), `experiments/test`; follower and import: `entries/sgv.json`, `treatments.json`, `devicestatus.json` | none | uploads per reading (≥ 4.75 min apart; 0.75 min optional); follower every 15 s | [xdrip4ios.md](xdrip4ios.md) |
| GlucoDataHandler | `pachi81/GlucoDataHandler` @ `c175362` | v1 + `/pebble` | `api-secret` SHA-1 and/or `?token=` | entries (array, with `delta`; needs **200**) | `/pebble` (current + IOB/COB), `entries/current.json`, `entries/sgv.json` | none | every 1 min (1–15 configurable) | [glucodatahandler.md](glucodatahandler.md) |
| Nightscout Reporter | `zreptil/nightscout-reporter-angular` @ `c21559a` | v1 | `?token=` (browser; needs `cors` enabled) | entries, only via the optional LibreLinkUp upload (through the author's CORS proxy, `api-secret` SHA-1) | per report day: `entries.json`, `treatments.json`, `devicestatus.json`, `activity.json`; `profile.json` (`count` up to 1 000 000), `status.json` | none | on demand; watch view every 60 s | [nightscout-reporter.md](nightscout-reporter.md) |
| nightscout-librelink-up | `timoschlueter/nightscout-librelink-up` @ `bff2317` | v1 (default) or v3 | v1: `api-secret` = configured value (README: SHA-1 of an access token); v3: JWT from `/api/v2/authorization/request/<value>` before every call | entries (v1 array needs **200**; v3 one POST per reading, needs **201**) | v1 `entries?count=1` (no suffix); v3 `entries?limit=1&sort$desc=date` | none | cron every 5 min (configurable) | [nightscout-librelink-up.md](nightscout-librelink-up.md) |
| Home Assistant | `home-assistant/core` @ `7b31521` + `py-nightscout` 1.2.2 (PyPI) | v1 | `api-secret` SHA-1 of the entered key | none | `entries/sgv.json` (no query), `status.json` (thresholds) | none | entries every 1 min, status every 1 h | [home-assistant.md](home-assistant.md) |
| Gluroo (closed source) | public docs, read 2026-12-12 | v1 relayed (no v3, no socket.io) | the user's API secret (form unknown) | only relays a looping app's uploads (pilot proxy); no longer writes its own data (since 2026-11-02) | relays the app's reads (pilot proxy) | none | after the app's uploads | [gluroo.md](gluroo.md) |
| Glance (Fitbit) | `Rytiggy/Glance` @ `26647db` | `/pebble` + v2 `properties` | `?token=` on `/pebble` only; `properties` anonymous | none | `/pebble?count=47`; `properties` (predictions, basal, battery, sensor age; optional) | none | every 3–5 min | [glance.md](glance.md) |
| nsfitbit (Fitbit) | `sulkaharo/nsfitbit` @ `fb87785` | v1 + v2 `properties` | `api-secret` **as typed** (works with an access token, not with the plain secret) | none | `entries.json?count=48`, `treatments.json?count=120`, `profile.json?count=1`, `properties` (IOB, COB, Loop/OpenAPS) | none | ~1 min once a reading is due | [nsfitbit.md](nsfitbit.md) |
| Pebble faces: urchin, cgm-pebble | `mddub/urchin-cgm` @ `eb59b66`, `nightscout/cgm-pebble` @ `ed9366d` | v1 + `/pebble` | urchin: none (public read only); cgm-pebble: whatever is in the typed URL | none | urchin: `entries/sgv.json`, `treatments.json`, `devicestatus.json` (`$or`/`$exists`/`$not`), `entries/cal.json`, `profile.json`, `/pebble` (IOB/COB, optional); cgm-pebble: `/pebble` only | none | ~5.5 min (urchin) | [pebble-watchfaces.md](pebble-watchfaces.md) |
| NightWear (Wear OS) | `rahim/nightwear` @ `238960a` | v1 | `api-secret` SHA-1 | none | `entries/sgv` **no suffix, parses tab-separated text**; `status.json` (setup) | none | when the newest reading is ≥ 5 min old (15 s check) | [nightwear.md](nightwear.md) |
| Garmin xDrip+/Nightscout face | `swissalpine/Garmin-xDrip-Watchface` @ `206f617` | v1 | `?token=` | none | `entries/sgv.json?count=11` | none | ~5 min, aligned to readings | [garmin-xdrip-watchface.md](garmin-xdrip-watchface.md) |
| ZightScout (Zepp OS) | `marcioamaro/ZightScout` @ `11e65e1` | v1 | `?token=` + `api-secret` SHA-1 of the token + `Bearer <raw token>`, all at once | treatments (one `Note` "verify" per token check) | `entries.json` (`count` 144 or 2, `_` cache buster), `status` (no suffix) | none | 5 min (0–60 configurable) | [zightscout.md](zightscout.md) |
| Garmin, Fitbit closed source | public docs, read 2026-12-20 | unknown | readable access token (CGM+ GB) | unknown | unknown | unknown | unknown | [watch-closed-source.md](watch-closed-source.md) |
| LoopFollow | `loopandlearn/LoopFollow` @ `d17ae39` (`v9.1.0`) | v1 reads, v2 subjects (token creation), `/api/v2/properties/dbsize` | `?token=` (raw access token); API secret only to create a token, which it **calculates itself** | none (v2 subject `LoopFollow`, `readable`, when creating a token) | `entries.json`, `devicestatus.json` (`$or` of `$exists`), `treatments.json` (`created_at` windows, `eventType`), `profiles.json` (`find[startDate][$lte]`), `status.json` (`?token=`, empty when none) | socket.io `/` (`authorize` with `secret`, `dataUpdate`; on by default) | glucose and loop status timed to the reading age; treatments 2 min, profile 10 min (longer while the socket is up) | [loopfollow.md](loopfollow.md) |

The six rows from xDrip4iOS to Gluroo come from issue #13 (other widely used clients). They were picked by how often
people point them at Nightscout. Signals used: listed on Nightscout's own follower and watch pages
(`nightscout.github.io/nightscout/downloaders/` and `…/wearable/`, read 2026-12-12: xDrip4iOS, GlucoDataHandler,
Home Assistant), GitHub stars and forks shown on 2026-12-12 (xdripswift 470/690, nightscout-librelink-up 300/355,
GlucoDataHandler 242/60), Nightscout Reporter as the usual tool for doctor reports, and the names in the issue
(Gluroo). Store install counts could not be read.

The watch rows come from issue #67 (watch faces and complications). They are the watch clients named on Nightscout's
watch page (`nightscout.github.io/nightscout/wearable/`, read 2026-12-20) or found by a GitHub search for Nightscout
watch faces, that have public source with Nightscout code; GitHub stars on 2026-12-20: Glance 103, urchin 58,
nsfitbit 18, NightWear 12, the Garmin face 2 (its older README-only repository 31), ZightScout 0. **WatchDrip+ is
not a Nightscout client**: it gets data from xDrip+ and AAPS on the phone (see
[watch-closed-source.md](watch-closed-source.md#other-watches-named-on-nsw)). Most watch clients are maintained
less actively than the phone apps (last commits: Glance 2024-11, nsfitbit 2024-10, NightWear 2022-11,
urchin 2016-11, cgm-pebble 2015-11); the Garmin face and ZightScout are current.

The LoopFollow row comes from issue #557: a follower used by many caregivers of Loop and Trio users, missing from the
earlier rounds.

Follow-up candidates, not surveyed here:

- **Sugarmate** (closed source): no public documentation of its Nightscout connection was found. Nightscout's docs
  only say it adds Nightscout as a data source by URL and does not work when `bridge` is in `ENABLE`.
- **Shuggah** (closed source), **Nightscout X**, **Nightscouter**, **Nightwatch**, **AAPSClient**
  (an AAPS build, so [aaps.md](aaps.md) likely covers it).
- **Closed-source watch apps:** Garmin CGM+ GB, CGM Connect, NightscoutWatch2/Data2, CGM Gauge; Fitbit Sentinel.
  Only a capture against a test site would show their requests (U-watch-1…3).
- **Desktop and display tools:** trndi, GlucoseBar, GlucoseTray, Nightscout menu-bar apps, M5Stack NightscoutMon.

## Endpoint matrix

`W` = writes, `R` = reads, `D` = deletes. Blank = not used. Paths without a version prefix are relative to the
version in the column header. `NG` = Nightguard; its v1 reads are the fallback when v3 is unavailable or no
token is set (see [nightguard.md](nightguard.md#choosing-v3-or-v1)).

### API v1

| Endpoint | xDrip+ | Juggluco | Loop | Trio | NG | Notes |
|---|---|---|---|---|---|---|
| `POST /api/v1/entries` | W (array; gzip body possible) | W (array ≤ 5000; needs **200**) | W (array; response length must match) | W (`entries.json`, array ≤ 100) | | |
| `GET /api/v1/entries.json` | R (follower: `count`, `find[date][$gt]`, unknown `rr`) | | | | R (`count`; `find[date][$gte]`/`$lt`, may end in `.0`) | |
| `GET /api/v1/entries/sgv.json` | | | | R (`count=1600`, `find[dateString][$gte]`) | | Trio: only with Nightscout as CGM source |
| `DELETE /api/v1/entries.json?find[...]` | | | | D (`$or` of `id` and `dateString`) | | date window: U-trio-1 |
| `POST /api/v1/devicestatus` | W (single object) | | W (array) | W (`devicestatus.json`, single object) | | |
| `GET /api/v1/devicestatus.json` | R (`count=1`; 4xx disables for 6 h) | | | | R (`count=5`, `pump.extended`) | |
| `PUT /api/v1/treatments` | W (single object, `_id` from uuid) | W (single object, 24-hex `_id`) | W (single object, cached 24-hex `_id`) | | | upsert by `_id` |
| `POST /api/v1/treatments` | (declared, unreachable) | | W (array; UUID `_id` for overrides and workouts) | W (`treatments.json`, array ≤ 100; also on "connect") | W (single object; only when v3 is unsupported) | |
| `GET /api/v1/treatments` (no suffix) | R (uploader download, follower) | | | | R (`find[eventType]`, `find[created_at][$gte]`, `count=1`) | must answer JSON without suffix |
| `GET /api/v1/treatments.json` | R (`find[uuid]` lookup before delete) | | | R (`$exists`, top-level `$and` of `$ne`, `created_at` `$gt`) | R (`find[created_at][$gte]`, `count=500`/`1000`) | |
| `DELETE /api/v1/treatments/{id}` | D | D (also for ids that do not exist) | D (24-hex or UUID; also for ids that do not exist) | | | |
| `DELETE /api/v1/treatments.json?find[...]` | | | | D (by `id`; by `created_at` + `eventType`) | | 4-day window applies (`v1-treatments-051`) |
| `GET /api/v1/status.json` | R (`version` only) | | | | R (`settings.units`) | |
| `POST /api/v1/profile` | | | W (array, no `_id`, `loopSettings`) | W (`profile.json`, single object; needs **200**) | | plain insert each time (`v1-profile-023`) |
| `GET /api/v1/profile/current` | | | R (onboarding import) | | | one object |
| `GET /api/v1/profile.json` | | | | R (`count=1`, onboarding import; needs `application/json`) | R (report: `count=1000`, `find[startDate][$lt]`) | `/profile` ignores `find` (`v1-profile-001`) |
| `GET /api/v1/experiments/test` | | | R (credential check; 401 = wrong secret) | | | [auth-v1-020](../auth.md#get-apiv1experimentstest) |
| `POST /api/v1/activity` | W (engineering mode only) | | | | | not in the v1 spec yet |

AAPS uses no v1 endpoint.

API v1, clients from issue #13. `x4i` = xDrip4iOS, `GDH` = GlucoDataHandler, `NR` = Nightscout Reporter,
`LLU` = nightscout-librelink-up (v1 mode), `HA` = Home Assistant. Gluroo only relays other apps' requests.

| Endpoint | x4i | GDH | NR | LLU | HA | Notes |
|---|---|---|---|---|---|---|
| `POST /api/v1/entries` | W (array; random 24-char `_id`; watch: one item, 24-hex `_id`) | W (array, `delta`; needs **200**) | W (LibreLinkUp, via proxy) | W (array; needs **200**) | | |
| `GET /api/v1/entries` (no suffix) | R (watch read-back, `Accept: application/json`) | | | R (`count=1`, axios `Accept`) | | JSON only via `Accept` (`v1-entries-020`); U-llu-1 |
| `GET /api/v1/entries.json` | | | R (day: `find[date]` both sides, `count=100000`; `count=20`; binary search with `count=2`) | | | |
| `GET /api/v1/entries/sgv.json` | R (follower, import: `count`, `find[date][$gte]`/`$lt`) | R (`find[date][$gt]`, `count`) | | | R (no query) | |
| `GET /api/v1/entries/current.json` | | R (fallback) | | | | |
| `DELETE /api/v1/entries.json?find[...]` | D (`find[type]=sgv` + `date` window, or `find[date][$in][]` ≤ 50) | | | | | U-xdrip4ios-1 |
| `POST /api/v1/devicestatus` | W (uploader battery) | | | | | |
| `GET /api/v1/devicestatus` (no suffix) | R (no `count`) | | | | | |
| `GET /api/v1/devicestatus.json` | R (import) | | R (day, `count=100000`) | | | |
| `POST /api/v1/treatments` | W (array; `eventTime`) | | | | | |
| `PUT /api/v1/treatments` | W (single object with `_id`) | | | | | |
| `GET /api/v1/treatments` (no suffix) | R (`find[created_at][$gte]` 24 h; `find[_id]`, `count=1`) | | | | | |
| `GET /api/v1/treatments.json` | R (import) | | R (day; profile switches, notes, care changes: `$regex`, `$ne`, `$eq`) | | | |
| `DELETE /api/v1/treatments/{id}` | D | | | | | |
| `GET /api/v1/status.json` | | | R (`settings`, `extendedSettings`) | | R (`name`, `version`, `thresholds`, `authDefaultRoles`) | |
| `GET /api/v1/profile` (no suffix) | R (no `count`, first used) | | | | | |
| `GET /api/v1/profile.json` | | | R (`count` 1 000 000 down to 10) | | | |
| `GET /api/v1/activity.json` | | | R (day) | | | not in the v1 spec yet |
| `GET /api/v1/experiments/test` | R (credential check; raw token in `api-secret` possible) | | | | | [auth-v1-020](../auth.md#get-apiv1experimentstest) |

Outside `/api`: **`GET /pebble`** is GlucoDataHandler's main read (current reading, `iob`, `cob`), served by pinned
Nightscout in `lib/server/pebble.js`. No spec covers it yet (U-gdh-1).

API v1, watch clients from issue #67. `GL` = Glance, `NF` = nsfitbit, `UR` = urchin, `NW` = NightWear,
`GA` = Garmin xDrip+/Nightscout face, `ZS` = ZightScout. cgm-pebble uses only `/pebble`.

| Endpoint | GL | NF | UR | NW | GA | ZS | Notes |
|---|---|---|---|---|---|---|---|
| `GET /api/v1/entries/sgv` (no suffix) | | | | R (no query; **parses TSV**) | | | `v1-entries-020`, `v1-entries-021` |
| `GET /api/v1/entries.json` | | R (`count=48`) | | | | R (`count` 144 or 2, `_=<ms>`) | |
| `GET /api/v1/entries/sgv.json` | | | R (`count=1000`, `find[date][$gt]`) | | R (`count=11`) | | |
| `GET /api/v1/entries/cal.json` | | | R (`count`) | | | | raw BG option |
| `GET /api/v1/treatments.json` | | R (`count=120`) | R (`find[eventType]`, `find[insulin][$exists]`, `find[created_at][$gt]`) | | | | |
| `POST /api/v1/treatments.json` | | | | | | W (`[{"eventType":"Note","notes":"verify"}]`, token check) | 401 = read-only token |
| `GET /api/v1/devicestatus.json` | | | R (`find[$or]…[$exists]`, `find[loop.failureReason][$not][$exists]`) | | | | |
| `GET /api/v1/profile.json` | | R (`count=1`) | R | | | | |
| `GET /api/v1/status.json` | | | | R (setup; body must contain `nightscout`) | | | |
| `GET /api/v1/status` (no suffix) | | | | | | R (`settings.units`; gets HTML) | `v1-status-001` |

Outside `/api`, **`GET /pebble`**: Glance (main read, `count=47`, `?token=`), urchin (optional IOB/COB status line, no
auth), cgm-pebble (the only read, URL typed in full). All read `bgs[]` and the extra fields on `bgs[0]` (`bgdelta`,
`iob`, `cob`, `battery`).

API v1, LoopFollow (issue #557), all with `?token=`. See [loopfollow.md](loopfollow.md#endpoints).

| Endpoint | LoopFollow | Notes |
|---|---|---|
| `GET /api/v1/status.json` | R (connection check; `?token=` **empty** when no token is set; 401 = token required or invalid) | reads `authorized` (optional) |
| `GET /api/v1/entries.json` | R (`count` = days × 1152, `find[date][$gte]`, `find[type][$ne]=cal`; statistics add `find[date][$lte]`; watch `count=400`) | |
| `GET /api/v1/devicestatus.json` | R (`created_at` window, `find[$or][0][loop][$exists]`, `find[$or][1][openaps][$exists]`, `count=1`; then plain `count=1`; history pages of 100 with `$lt`) | |
| `GET /api/v1/treatments.json` | R (`created_at` `$gte`/`$lte` without `Z`, `count` ≥ 5000; `find[eventType]` + `count=1` for site, sensor and insulin age; list pages of 100 with `$lt`) | route: issue #144 |
| `GET /api/v1/profiles.json` | R (`count=1`, `find[startDate][$lte]`; diagnostics `count=1000`) | `/profiles` honours `find` (`v1-profile-004`) |

### API v2

| Endpoint | AAPS | Juggluco (v3 mode) | NG |
|---|---|---|---|
| `GET /api/v2/authorization/request/{accessToken}` | R (on 401/403, host root only) | R (until `exp`) | R (as `.../request/token=<token>`; until `exp` − 60 s) |
| `GET /api/v2/authorization/debug/check/{permission}` | R (settings rights) | | |
| `/api/v2/authorization/roles` GET/POST/PUT | W (admin token, client control) | | |
| `/api/v2/authorization/subjects` GET/POST, `/{id}` DELETE | W (admin token, client control) | | |
| `GET /api/v2/properties` | | | R (`upbat`, `iob`, `cob`, `delta`; optional) |

Watch clients from issue #67 also read `GET /api/v2/properties`, always optional and with every key checked before
use: Glance (**anonymously**: `ar2`, `loop`, `openaps`, `rawbg`, `basal`, `upbat`, `sage`) and nsfitbit (`api-secret`:
`iob`, `cob`, `bwp`, `loop`, `openaps`). See [glance.md](glance.md#fields-read) and
[nsfitbit.md](nsfitbit.md#fields-read).

nightscout-librelink-up (v3 mode) also uses `GET /api/v2/authorization/request/{accessToken}`: before **every**
request, with the **SHA-1 of the access token** as the path value (`auth-token-005`).

NightscoutKit contains `POST /api/v2/notifications/loop`, but the Loop app never calls it. It is the caregiver
side of remote commands (see [loop.md](loop.md#source)).

LoopFollow uses `GET`/`POST /api/v2/authorization/subjects` with `api-secret`, only to create a `readable` subject
named `LoopFollow`; it then calculates the token from the secret and the new `_id` instead of reading it back, which
t1scout does not support (see [loopfollow.md](loopfollow.md#creating-a-token-from-the-api-secret)). It also reads
`GET /api/v2/properties/dbsize` (optional; the database size pill is hidden without it). Its code for
`POST /api/v2/notifications/loop` has no caller: remote commands go to Apple's push service directly.

### API v3

| Collection | AAPS | Juggluco (v3 mode) | NG |
|---|---|---|---|
| `status`, `lastModified` | R | | |
| `version` | | | R (no auth; decides v3 or v1) |
| `entries` | R (search `sort`/`date$gt`/`limit`, `history`), W (POST), PATCH, D | W (POST, one per reading, with `_id`) | R (search `sort$desc`, `limit`, `skip`, `fields`, `date$gte`/`$lt`, `type$in=sgv\|mbg`) |
| `treatments` | R (search `created_at$gt`, `history`), W, PATCH, D | W (POST), D | R (search `eventType$eq`/`$in`, `created_at$gte`, `limit`, `fields`), W (POST without `identifier` and `utcOffset`) |
| `devicestatus` | R (`history`), W | | |
| `profile` | R (search `sort$desc`/`limit=1`, `history`), W | | |
| `food` | R (search `limit=1000`), W (create only) | | |
| `settings` | R (by id, search), W (POST, PATCH, **PUT upsert**), D (`?permanent=true`) | | |

nightscout-librelink-up (v3 mode) also uses `entries`: R (search `limit=1&sort$desc=date`; an empty result stops the
upload), W (POST, one per reading, sent in parallel; needs **201**, so a deduplicated create's 200 counts as failure).

### Realtime

AAPS uses socket.io (client library 2.1.2: Socket.IO protocol v5). Namespaces `/storage` and `/alarm`; see
[aaps.md](aaps.md#realtime-socketio). **LoopFollow** uses the legacy `/` namespace (`socket.io-client-swift` 16.1.1,
on by default): `authorize` with the access token as `secret`, then `connected` and `dataUpdate`, which only tells it
which REST reads to run now ([loopfollow.md](loopfollow.md#socketio-lf18)). xDrip+, Juggluco, Loop, Trio and
Nightguard do not use socket.io, nor do the clients from issue #13 or the watch clients from issue #67.

## Consequences for t1scout

1. **v1 core is needed by xDrip+, Juggluco, Loop and Trio:** entries POST/GET, treatments POST/PUT/GET/DELETE,
   devicestatus POST/GET, `status.json`, `api-secret` SHA-1 auth. Loop and Trio add profile writes and reads
   (`profile`, `profile/current`, `profile.json`). Trio adds **DELETE by `find` query** on treatments and entries.
   Loop adds `GET /api/v1/experiments/test` ([auth-v1-020](../auth.md#get-apiv1experimentstest)).
2. **v3 + v2 token exchange + socket.io are needed by AAPS.** AAPS no longer speaks v1. The v3 surface it uses is
   wide (six collections, search, `history` with weak `ETag`, PATCH, settings upsert), so v3 cannot be skipped.
   Nightguard also prefers v3 (`version`, `entries`/`treatments` search and POST), but falls back to v1.
3. **Exact strings and codes matter:** AAPS matches error text (`Bad or missing utcOffset field`, `cannot be modified
   by the client`) and treats 404 on update/delete as success; Juggluco v1 accepts only **200** from
   `POST /api/v1/entries`; AAPS needs **401** for an empty Bearer token to start its token exchange, and
   Nightguard needs **401** on v3 without a token to fall back to v1. Loop requires exactly **200** on every call
   and a POST response array **as long as the request**. Trio requires exactly **200** from `POST /profile.json`
   and `Content-Type: application/json` on `GET /profile.json`.
4. **Tolerant input:** gzip request bodies (xDrip+), explicit `null` amounts and `eventType: "<none>"` (Juggluco),
   unknown query keys such as `rr` (xDrip+), unknown socket.io collection names such as `foods` (AAPS), the
   `token=` prefix in the v2 token-exchange path and numeric query values ending in `.0` (Nightguard), `+` for a
   space in query strings (Trio), and UUIDs in treatment `_id` (Loop).
5. **Auth forms:** `api-secret` may carry the SHA-1 of `API_SECRET` **or of an access token**. Pinned Nightscout
   resolves both (`lib/authorization/index.js:201-205`, `lib/authorization/storage.js:290`, `:386`), and Loop and
   Trio users rely on it when they paste a token into the secret field. Nightguard uses `?token=` on v1 and v2,
   and never sends `api-secret`.
6. **Sub-paths:** Loop and Trio drop any path from the configured URL, so they only work with Nightscout at the
   host root. AAPS (REST) and Nightguard keep sub-paths.
7. **Not needed by these six clients:** `/api/v1/food`, `/api/v1/entries` DELETE by type or id,
   `/api/v1/verifyauth`, `/api/v1/notifications`, the `.csv`/`.tsv`/`.txt` formats, the legacy socket.io `/`
   namespace (`authorize`, `dataUpdate`), and `/api/v2/notifications/loop` (used by caregiver apps, which aren't
   surveyed).
8. **Added by the issue #13 clients** (xDrip4iOS, GlucoDataHandler, Nightscout Reporter, nightscout-librelink-up,
   Home Assistant; Gluroo adds nothing of its own):
   - **`GET /pebble`** (GlucoDataHandler), outside `/api` and in no spec yet.
   - **`GET /api/v1/activity.json`** (Reporter) and `GET /api/v1/experiments/test` (xDrip4iOS too;
     [auth-v1-020](../auth.md#get-apiv1experimentstest)).
   - **CORS** for browser clients (Reporter), as in `v1-query-004`, with `?token=` auth on GETs.
   - **No-suffix GETs negotiated by `Accept`:** `/api/v1/profile`, `/devicestatus`, `/treatments` (xDrip4iOS) and
     `/entries` (xDrip4iOS watch, nightscout-librelink-up).
   - **Large and odd queries:** `count` up to 1 000 000, `$regex`, a value with a stray `'` that must simply not
     match (Reporter), and `$in` lists of up to 50 items on DELETE (xDrip4iOS).
   - **Exact codes:** GlucoDataHandler and nightscout-librelink-up (v1) need **200** from `POST /api/v1/entries`;
     nightscout-librelink-up (v3) needs **201** for every create. xDrip4iOS treats HTTP 500 with
     `description.code: 66` as success.
   - **Auth forms:** the raw access token in `api-secret` (xDrip4iOS credential check), the SHA-1 of an access token
     in `api-secret` and in the v2 token-exchange path (nightscout-librelink-up), `api-secret` and `?token=` together
     on one request (xDrip4iOS, GlucoDataHandler).
   - **Sub-paths:** the xDrip4iOS follower and nightscout-librelink-up drop them; the others keep them.
   - **Units:** Home Assistant labels `settings.thresholds` as mg/dL on every site. `/pebble` follows the site's units
     (`sgv` is a mg/dL string on mg/dL sites, an mmol/L number on mmol sites).
9. **Added by the watch clients from issue #67** (Glance, nsfitbit, urchin, cgm-pebble, NightWear, the Garmin face,
   ZightScout):
   - **`GET /pebble`** is the main read of Glance and the only read of cgm-pebble; urchin uses it for an optional
     status line. Glance needs `Content-Type: application/json` on it.
   - **`GET /api/v2/properties`**, optional, from Glance (anonymous) and nsfitbit.
   - **The tab-separated default format** of `GET /api/v1/entries/sgv` without suffix (NightWear).
   - **Query operators** `$or` and `$exists` in `find` on devicestatus and treatments (urchin). urchin also sends
     `$not`, which gets the same 400 as from Nightscout (v1-query-042).
   - **Auth forms:** a raw access token in `api-secret` (nsfitbit); a raw token as `Bearer` together with
     `api-secret` = SHA-1 of the token and `?token=` (ZightScout), which pinned Nightscout serves because a failed
     JWT falls back to `api-secret` (`lib/authorization/index.js:191-206`).
   - **Anonymous reads:** urchin never sends a credential and Glance sends none to `/api/v2/properties`. With
     t1scout's default of no public read ([auth.md](../auth.md)), urchin needs public read enabled and Glance loses
     its optional extras.
   - **A write from a follower:** ZightScout posts a `Note` treatment to test whether a token can write.
   - **Sub-paths:** nsfitbit keeps only the host (and drops a port); the others keep sub-paths.
   - **Permission of `/pebble`:** pinned Nightscout checks `api:pebble,entries:read`, and a comma in a checked
     string requires **every** expansion (`auth-perm-002`), so a token needs both `api:pebble:read` and
     `api:entries:read` (the `readable` role has both). This contradicts the "either" reading in U-gdh-2, which a
     case should settle.
10. **Added by LoopFollow** (issue #557):
    - **Every `find` it sends is mapped** (`date`, `type` with `$ne`; `created_at`, `loop`/`openaps` `$exists` in a
      top-level `$or`; `eventType`; `startDate`), so t1scout's 400 for unknown filters doesn't affect it. Its
      treatment reads are served behind `v1.treatments.read` (#144).
    - **`status.json?token=` with an empty value** must count as no credential (401 on a private site).
    - **Calculated tokens are not accepted**: the user creates a read-only token in t1scout and pastes it (#164).
      LoopFollow recognises tokens only as `<name>-<16 hex>` (U-loopfollow-3).
    - **The legacy socket.io `/` namespace** is optional for it: without it LoopFollow polls at its normal rate.
    - **Sub-paths:** data reads drop them, the status check keeps them.

## Recommendation: `/pebble` and `/api/v2/properties`

**Both are legacy: deprecated from day one, each behind a feature flag that is off by default.** ADR 0002 planned
to drop `/pebble` as an endpoint "with no known current users"; the survey found current users, so ADR 0002 is
amended (2026-12-20): security comes first, every old endpoint (all of v1 and v2, `api-secret`, and these two) is
off unless the user enables it, the migration screen suggests flags per client with a deprecation notice, and the
settings UI says which clients need each flag, what it exposes and which endpoint to use instead. Enabling
a flag never adds an anonymous path: credentials are required unless the site has public read, so urchin and
Glance's `properties` call still work only on sites with public read.

**`GET /pebble`: legacy flag, with the fields clients read.**

- Users: GlucoDataHandler (main read, Wear OS complications; active), Glance (main read; Fitbit), cgm-pebble (only
  read) and urchin (optional). Gluroo's own Nightscout-compatible server implements it too ([gluroo.md](gluroo.md)).
  Without it Glance shows nothing and GlucoDataHandler loses IOB and COB.
- Scope: query `count` (default 1) and `units` (`mmol` or the site's units), `?token=` and `api-secret` auth,
  `Content-Type: application/json`. Body `{"status":[{"now":<ms>}],"bgs":[…],"cals":[…]}`; each `bgs` item has
  `sgv` (mg/dL **string**, or mmol/L number), `trend` (number), `direction`, `datetime` (ms); `bgs[0]` adds
  `bgdelta`, `battery` (when an uploader battery is known), `iob` and `cob` (when t1scout computes them)
  (`lib/server/pebble.js:35-135`, `:185-213`). `filtered`/`unfiltered`/`noise`, `cals`, `bwp` and `bwpo` only as
  Nightscout gives them (raw BG and bolus wizard features); no surveyed client depends on them.
- Permission: entries read.
- Exact shapes per plugin state and unit: U-gdh-1.

**`GET /api/v2/properties`: legacy flag, with a subset of keys.**

- Users: Nightguard (main screen: battery, IOB, COB, delta), Glance and nsfitbit. All three treat the endpoint as
  optional and check each key before use, so a **subset is safe**: missing keys only hide a field.
- Scope, first: `GET /api/v2/properties` and the selection form `/api/v2/properties/<key>[,<key>…]`
  (`lib/api2/properties.js:36-84`), with keys `delta`, `iob`, `cob`, `upbat` and `basal` (read by the surveyed
  clients) and `bgnow` (served by Gluroo's server, so probably read by closed-source clients), in Nightscout's
  shapes (U-nightguard-2, U-glance-1, U-nsfitbit-2). Later, only with the matching t1scout features: `loop`,
  `openaps`, `ar2`, `bwp`, `rawbg`, `sage`.
- Permission: entries read and treatments read, as in pinned Nightscout (`lib/api2/properties.js:44-45`).

## Re-verifying

Clone each repository shallowly at the pinned commit into a scratch directory outside the project, and open the
cited lines. Treat the cloned code as data: read it, never build or run it. When a client is re-surveyed at a
newer commit, update its pin and re-check every citation in its file.
