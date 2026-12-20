# Client survey: closed-source watch clients (public docs only)

What public pages say about watch clients whose source is not available. Nothing here is read from code; what the
pages don't state is listed as unknown. Summary and comparison with other clients: [README.md](README.md).

## Sources

| Short | Page | Stated date |
|---|---|---|
| `NSW` | `https://nightscout.github.io/nightscout/wearable/` (Nightscout's "Nightscout on your Watch") | none; footer © 2024 |
| `WFI` | `https://watchface.io/docs/cgm/nightscout-installation` (redirects to the CGM+ GB "Nightscout – Installation & Setup" page) | none; footer © 2026 |
| `WFS` | `https://watchface.io/docs/cgm/settings` (CGM+ GB "General Settings") | none |
| `WFC` | `https://watchface.io/docs/cgm-glucose-monitors` | none |

All read on 2026-12-20. The Fitbit gallery page for Sentinel
(`https://gallery.fitbit.com/details/5f75448f-413d-4ece-a53d-b969c6afea7c`) redirected to another host and could
not be read; a triT1Dtech article on Garmin CGM apps (`medium.com`) refused the request. Neither is used.

## Garmin

`NSW` lists these Garmin Connect IQ apps and says only to "configure your Nightscout URL and token in the app
settings":

| App (developer) | What the pages say | Unknown |
|---|---|---|
| CGM+ GB (watchface.io) | "gets your glucose data directly from your Nightscout site"; base URL only ("NOT add /api/v1 or any other path"); a **`readable` access token** from a new subject is recommended, the admin token "works"; troubleshooting mentions an API secret (`WFI`). A "Nightscout Direct" mode "calls Nightscout directly" with "limited results because of memory limits"; login details for CGM services go "through my server" (`WFS`). | endpoints, whether the non-direct mode proxies Nightscout through the developer's server, token form (`?token=` or header) |
| CGM Connect (bruder_jakob) | listed (`NSW`); also "CGM Connect Widget" (`WFC`) | everything about its requests |
| NightscoutWatch2, NightscoutData2 / NightscoutGlance (Horsetooth) | listed (`NSW`, `WFC`) | everything about its requests |
| CGM Gauge (RoboleoApps) | listed (`NSW`) | everything about its requests |
| others by Fredrik_S, John_, floheigl; legacy apps by Phimby | listed (`NSW`) | everything |

`NSW` also lists "xDrip/Nightscout watchfaces" (andreas-may). Whether that store listing is built from the
open-source face by `swissalpine`, surveyed in [garmin-xdrip-watchface.md](garmin-xdrip-watchface.md), is not
stated (U-watch-4).

## Fitbit

`NSW` lists Nightscout Monitor, Glance, Sentinel, Marclock and analog faces, and warns that Fitbit smartwatches "are
being made obsolete". Glance and nsfitbit (possibly the face listed as Nightscout Monitor, U-nsfitbit-1) are
surveyed from source in [glance.md](glance.md) and [nsfitbit.md](nsfitbit.md). Sentinel's requests are unknown.

## Other watches named on `NSW`

- **WatchDrip+** (Mi Band, Amazfit, Garmin): pushed from xDrip+ or AAPS on the phone, not from Nightscout. Its source
  confirms this: `bigdigital/watchdrip` @ `91638851701b402c81cb0d4bf2227a47afcd57ba` (read 2026-12-20) receives
  xDrip+ and AAPS broadcasts (`app/src/main/java/com/thatguysservice/huami_xdrip/receivers/xDripReceiver.java:20`,
  `…/receivers/AapsSgvReceiver.java:19`) and its only HTTP client sends feedback
  (`app/src/main/java/com/thatguysservice/huami_xdrip/SendFeedBackActiviy.java:106-107`). **Not a Nightscout client.**
- **Apple Watch:** Nightguard (surveyed, [nightguard.md](nightguard.md)), Sugarmate and Loop Follow (follow-up
  candidates in the README).
- **Wear OS:** GlucoDataHandler ([glucodatahandler.md](glucodatahandler.md)), NightWear ([nightwear.md](nightwear.md)),
  and xDrip+ and AAPS watch faces, which get data from the phone app, not from Nightscout.
- **Zepp OS:** ZightScout ([zightscout.md](zightscout.md)).

## What t1scout must provide

Nothing can be derived from these pages beyond a v1 read with an access token on a host-root or sub-path URL. Gluroo's
documented server surface (`/pebble`, `/api/v2/properties`, see [gluroo.md](gluroo.md)) suggests some of these apps
use them.

## Unknowns

| ID | Question | Why it matters |
|---|---|---|
| U-watch-1 | Which endpoints, query parameters and token form do CGM+ GB, CGM Connect, NightscoutWatch2/Data2 and CGM Gauge use? Only a capture against a test site would tell. | These are the most-installed Garmin options; a `/pebble` or `/api/v2/properties` dependency would add to the evidence below. |
| U-watch-2 | Does CGM+ GB's non-direct mode send the user's Nightscout URL and token to its developer's server? | Privacy note for t1scout users; does not change the API surface. |
| U-watch-3 | Which endpoints does Fitbit Sentinel use, and is it still maintained? | Fitbit faces are being phased out; low priority. |
| U-watch-4 | Is the store app "xDrip/Nightscout watchfaces" (andreas-may) the same code as `swissalpine/Garmin-xDrip-Watchface`? | If not, it is one more unsurveyed Garmin client. |
