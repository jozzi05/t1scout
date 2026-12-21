# ADR 0001: Rust backend, React frontend, SQLite storage

- Status: accepted
- Date: 2026-12-12

## Context

t1scout replaces Nightscout for individual users who self-host. Priorities: low memory, the simplest
possible deployment, compatibility with Nightscout's socket.io realtime channel, and a codebase that agents
can work on safely in small increments. Scale is one person with a handful of connections.

## Decision

- **Backend:** Rust with axum, sqlx and SQLite (WAL mode). Storage goes through a small repository layer
  so Postgres can be added later without touching handlers; the collection table layout and shared document
  model are defined in [ADR 0006](0006-storage-schema.md).
- **Realtime:** `socketioxide` for socket.io compatibility.
- **Frontend:** React + Vite + TypeScript, built to static assets embedded in the binary.
- **Testing:** Vitest browser mode for components and pages (mocked typed API client);
  a few Playwright end-to-end tests against the real binary.
- **Toolchain:** mise with pinned versions; Docker for integration tests and production images.

## Alternatives considered

- **Elixir/Phoenix (LiveView):** faster UI iteration, no separate frontend. Rejected: higher idle memory
  (~60–100 MB vs ~10–20 MB), and no mature socket.io server: we'd have to build and maintain one.
- **Postgres from day one:** rejected for v1; it adds a second service to every self-hosted deployment.

## Consequences

- Single static binary (plus Docker image of ~20 MB), easy on Raspberry Pi and free tiers.
- Separate frontend toolchain (Node/pnpm) in development; Rust compile times are mitigated with sccache.
