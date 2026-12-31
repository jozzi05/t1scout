# Client survey: Gluroo (closed source, public docs only)

What Gluroo's public documentation says about how it uses the Nightscout API. Gluroo is closed source, so nothing
here is read from code; everything not stated in the pages below is listed as unknown. Summary and comparison with
other clients: [README.md](README.md).

## Source

| Page | Stated date |
|---|---|
| `https://gluroo.com/support/gluroo-global-connect-ggc-nightscout-compatible-api/` ("GGC") | last updated 2026-11-02 |
| `https://gluroo.com/support/nightscout-double-write-proxy/` ("Proxy") | none; marked as a pilot |
| `https://gluroo.com/support/gluroo-nightscout-integration-for-loop/` ("Loop page") | last updated 2022-10-14; says Gluroo was alpha-only then |

Read on 2026-12-12. Citations name the page and quote it briefly.

Gluroo is a commercial, caregiver-oriented diabetes app (shared log of glucose, food and insulin). Nightscout's
docs do not list it; it is in this survey because issue #13 names it and because its relation to Nightscout is
unusual. **Gluroo is mostly a Nightscout-compatible *server*, not a client:**

- **GGC** makes Gluroo's own cloud act as "a (partial) Nightscout server" (GGC). DIY apps (Loop, Trio, xDrip+, …) use it
  instead of a Nightscout site. This is a competing implementation of the same API, not a consumer of t1scout.
- **Writing into a user's Nightscout has ended:** "As of November 2, 2026, Gluroo no longer supports writing data of
  any kind into a Nightscout instance" (GGC). The older feature that mirrored Gluroo data into a "regular"
  Nightscout site (Loop page) "has been retired" (Proxy).
- **The Double-Write Proxy (pilot) is the only part that calls a user's Nightscout.** A looping app points at
  Gluroo, and Gluroo forwards: "Everything your app uploads goes to your Nightscout first", then copies accepted
  uploads to GGC. Reads go to the user's Nightscout by default ("Your app reads from your Nightscout by default"),
  switchable per account or with the request headers `Prefer-GGC` / `Prefer-NS` (Proxy). "Nothing from Gluroo is
  written to your Nightscout" (Proxy).

## What reaches a user's Nightscout (Proxy)

| Aspect | Documented | Unknown |
|---|---|---|
| Endpoints | uploads and reads of the looping app are relayed; "no Socket.IO or v3 pass-through", so AndroidAPS is not supported | which v1 paths are relayed; whether query strings and headers pass unchanged |
| Credential | the user's Nightscout **API secret**, stored encrypted, "only ever sent to your Nightscout" | sent as SHA-1 `api-secret`, `?secret=`, or as the app sent it |
| Timing | sync "after your app's next upload (usually within 5 minutes)" | any polling of Nightscout by Gluroo itself |
| Limits | id mapping kept for 3 days; uploads up to 20 MB | behaviour on Nightscout errors (retry, pass-through of status codes) |

## GGC as a reference (Gluroo's own server)

Not a client of t1scout, but useful as a second implementation of the same contract. GGC serves "only the endpoints
listed": v1 entries (GET incl. `sgv`, `current`; POST), treatments (GET/POST/PUT/DELETE), devicestatus (GET/POST),
`profile/current` (GET), profile (POST), `/api/v2/properties` (`bgnow`, `delta` only), `status.json`, `verifyauth`,
`/pebble`, `experiments/test` and a Socket.IO endpoint. Its `/api/v2/*` and `/api/v3/*` entries routes "are aliases of
the v1 handlers" with "no `/api/v3` collections". Auth is `api-secret` as SHA-1 or `?token=` with the **plain**
secret; "access is all-or-nothing" with no read-only tokens. Limits: 5,000 authenticated requests per account per
UTC day, at most 40 treatments per request, poll "never more than once every 2 minutes", 429 without `Retry-After`
(GGC).

This independently confirms the surface the open-source clients need (v1 core, `/pebble`, `experiments/test`,
`/api/v2/properties`) and that clients cope without v3.

## What t1scout must provide for Gluroo

Nothing beyond what the relayed apps already need (see their surveys), provided the proxy relays requests
unchanged. Gluroo does not write its own data into t1scout.

The credential checks `verifyauth` and `experiments/test` sit behind the legacy flags `v1.verifyauth` and
`v1.experiments.test` ([auth.md](../auth.md#get-apiv1verifyauth)). A secret sent as `?secret=` is read only with group
`api-secret` and `api-secret.query` on ([legacy-flags.md](../legacy-flags.md)); otherwise it counts as a bad credential.

## Unknowns

| ID | Question | Why it matters |
|---|---|---|
| U-gluroo-1 | Which requests, headers and credential form does the Double-Write Proxy send to a user's Nightscout? | Only a capture against a test site would tell; the docs don't say. |
| U-gluroo-2 | Is the proxy available beyond the pilot, and does Gluroo read from a user's Nightscout in any other feature (e.g. as a data source)? | Decides whether Gluroo is a client t1scout should test at all. |
