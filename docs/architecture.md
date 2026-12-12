# Architecture and codebase map

**Check this before writing new code.** It lists where things live and which shared building blocks exist,
so nothing gets built twice. Update it in the same PR whenever you add a module, a shared helper or a
catalog component.

Status: the layout below is the **plan** from the ADRs. Entries move from *planned* to *exists* as code lands.

## Shape

One binary serves the API, the realtime channel and the embedded UI, backed by one SQLite file.

```
clients (xDrip+, AAPS, Loop, …)          browser (React UI)
          │  HTTP v1/v2/v3, socket.io            │  HTTP (typed API client)
          ▼                                      ▼
   ┌──────────────────────── t1scout binary ────────────────────────┐
   │ http ──▶ domain ──▶ storage ──▶ SQLite                          │
   │   │        ▲                                                    │
   │   └─ auth, audit, realtime (cross-cutting)      embedded web UI │
   └─────────────────────────────────────────────────────────────────┘
```

## Backend: `crates/t1scout/` (planned)

| Module | Responsibility | Rules |
|---|---|---|
| `main.rs` | Start-up and shutdown only | No logic |
| `config` | Typed configuration from environment variables | One place for all settings |
| `http` | Routes per API version (`v1`, `v2`, `v3`), request parsing, response mapping, UI serving | Thin handlers; no SQL; no business rules |
| `domain` | Nightscout data rules: entries, treatments, device status, profiles, food, settings | No HTTP or SQL types |
| `storage` | All SQL (sqlx), migrations, the SQLite/Postgres seam | Plain functions over a pool; bound parameters only |
| `auth` | Legacy secret/tokens, JWT, passkeys, GitHub sign-in, permissions | Every endpoint declares its permission |
| `audit` | Append-only audit log | Every write and auth event goes through it |
| `realtime` | socket.io compatibility | Authenticates before sending data |

## Frontend: `web/src/` (planned)

| Folder | Responsibility | Rules |
|---|---|---|
| `api/` | Typed API client + fixtures for tests | The only place that talks to the server |
| `components/` | The component catalog | Each component has catalog entry, tests, screenshots |
| `pages/` | Screens assembled from catalog components | No one-off styled elements, no direct fetching |
| `i18n/` | Translations (`en`, `pl`) | Every user-visible string |
| `lib/` | Shared helpers: glucose units and formatting, dates | Formatting only through these |

## Other

| Path | What |
|---|---|
| `compat/` (planned) | API compatibility harness: cases run against real Nightscout and t1scout |
| `scripts/` | Repo tooling (commit message check and its tests) |
| `.githooks/` | Secret scan and commit message hooks |
| `.claude/skills/` | Agent procedures and review checklists |

## Shared building blocks

Use these instead of writing your own. *None exist yet*; add each one here when it lands.

| Building block | Where | Use for |
|---|---|---|
| | | |
