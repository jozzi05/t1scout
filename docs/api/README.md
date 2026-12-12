# API compatibility specification

This folder will hold the full analysis of the Nightscout API that t1scout must reproduce.
It is the benchmark for "drop-in replacement".

Planned contents (produced in milestone M1, see the [roadmap](../roadmap.md)):

- **Client survey:** which endpoints, parameters, headers and realtime events each real client uses
  (xDrip+, AAPS, Loop, Trio, Juggluco, Nightguard, and others). This decides the v1/v2 surface we support.
- **Endpoint specs:** per endpoint: request format, query language (`find[...]`, `count`, sorting),
  response shape and formats (`.json`, `.csv`, `.tsv`, `.txt`), status codes, error bodies, auth rules.
- **Auth:** `api-secret` (SHA1), access tokens, roles and permissions, JWT for v3.
- **Realtime:** socket.io events and payloads.
- **Compatibility cases:** request/response cases run against a pinned real Nightscout in Docker
  and against t1scout, compared in CI.
