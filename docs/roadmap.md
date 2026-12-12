# Roadmap

Phases map to GitHub milestones. Each phase is broken into small issues.

| Phase | Goal | Done when |
|---|---|---|
| **M0: Foundation** | Repo, guardrails, CI, review skills, workflow | CI green on `staging`; branch rules on; agents can deliver a PR end-to-end |
| **M1: API analysis** | Full spec of the Nightscout API we must match | `docs/api/` complete; compatibility harness runs cases against real Nightscout in Docker |
| **M2: Core server + storage** | Rust server, SQLite schema, v1 + v3 read/write for entries, treatments, devicestatus, profile, food, settings | Compatibility cases pass for core collections |
| **M3: Auth + audit** | Legacy `api-secret` + tokens + JWT (compatible), passkeys, GitHub sign-in, scoped device tokens, audit log | Clients authenticate unchanged; new auth works; every change is audited |
| **M4: Realtime** | socket.io compatibility for clients that use it | Realtime cases pass |
| **M5: UI foundation** | React app, component catalog, i18n (en/pl), units, layout, auth screens | Catalog + screenshots for every component |
| **M6: Migration** | Guided import from an existing Nightscout (API + token; Mongo URL; JSON export), continuous sync until cutover | Import of a generated Nightscout dataset round-trips exactly |
| **M7: Monitoring UI** | Live chart, status, treatments, alarms, browser push notifications | Feature parity with daily Nightscout use |
| **M8: Reports** | Redesigned, more detailed reports | Report set agreed and shipped |
| **M9: Release + deploy** | Docker image, binaries (amd64/arm64), one-click deploy guides, deploy skill | First tagged release |

Order is roughly sequential, but M5 (UI foundation) can run in parallel with M2–M4.
