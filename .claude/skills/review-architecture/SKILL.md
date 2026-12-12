---
name: review-architecture
description: Design and architecture review of a t1scout pull request - fits the ADRs, reuses existing code instead of reinventing it, respects layer boundaries, and stays as simple as the problem allows (no over-engineering). Run on every PR that adds or changes code, dependencies or structure. Also use it before starting a design, as a self-check.
---

# Review: architecture, reuse and simplicity

t1scout serves **one person with a handful of connections**. It must stay small enough that a volunteer
can understand it in an afternoon and an agent can change it safely. Every piece of structure has to earn
its place by solving a problem we have today.

Read first: [docs/architecture.md](../../../docs/architecture.md) (the codebase map) and the ADRs in `docs/adr/`.

## Checklist

**1. Fits the decisions we've made**
- [ ] Consistent with the ADRs (stack, API scope, auth/audit, frontend stack, …).
- [ ] If the PR changes or adds a lasting decision (new dependency with wide reach, new layer, new storage
      approach, new protocol), it includes a new ADR or an update to an existing one.

**2. Reuse: don't reinvent the wheel**
- [ ] Before accepting new code, look for what already does it: check `docs/architecture.md`, then search
      (`rg`) for similar names, types and logic. Duplicated logic is a finding, even if it's "slightly different".
- [ ] Shared concerns use the shared building blocks (listed in `docs/architecture.md`), e.g. the glucose unit
      formatter, the typed API client, the error type, the audit logger, catalog components.
- [ ] New helpers that others will need are put where others will find them, and added to `docs/architecture.md`.
- [ ] No new dependency when the standard library or an existing dependency does the job in a few lines.
      A new dependency needs a reason in the PR: what it saves, maintenance status, size, license.

**3. Boundaries and layers**
- Backend: `http` (routing, request parsing, response mapping) → `domain` (rules, no I/O types)
  → `storage` (all SQL). Cross-cutting: `auth`, `audit`, `config`.
  - [ ] Handlers are thin: parse, call domain, map result. No SQL and no business rules in handlers.
  - [ ] No SQL outside `storage`; no HTTP or axum types inside `domain` or `storage`.
- Frontend: `pages` assemble `components` (the catalog); data comes only through the typed API client in `api/`;
  formatting through shared `lib/` helpers.
  - [ ] Components don't fetch data; pages don't contain styled one-off elements.
- [ ] Dependencies between modules point one way; no cycles; no reaching into another module's internals.

**4. Simplicity: no over-engineering**

Ask of each new type, trait, module, option and abstraction: *what problem does this solve today?*
If the answer is "later", "flexibility" or "in case", it's a finding.

Red flags (each is a finding unless the PR shows the concrete need):
- A trait, interface or generic with **one implementation** (exception: the storage seam allowed by ADR 0001, and test doubles where a real dependency can't be used).
- Configuration options, feature flags or settings **nobody asked for**.
- Plugin systems, registries, event buses, dependency-injection frameworks, builders for simple structs.
- Layers that only pass calls through ("service" wrapping a "repository" wrapping a function).
- Generic "utils"/"helpers"/"common" modules collecting unrelated code.
- Caching, queues, background workers, pooling or concurrency for a problem that doesn't have load.
- Microservices, extra processes or extra infrastructure (Redis, message brokers) - one binary, one SQLite file.
- Premature performance work without a measurement showing the need.
- Abstractions over the frontend framework (custom state managers, wrapper components that only forward props).
- Code written for future tickets. Build what the issue asks; the next issue can extend it.

Also check the opposite failure: copy-paste instead of a function, magic numbers instead of a named constant,
a 300-line function instead of three clear ones. Simple is not the same as sloppy.

**5. Size and shape**
- [ ] Files stay focused: a file over ~400 lines or a function over ~60 lines needs a reason.
- [ ] Names say what things are in domain language (entries, treatments, device status), consistent with
      existing code and with Nightscout's terms where clients see them.
- [ ] Public surface is minimal: things are private unless another module needs them.

**6. Map kept current**
- [ ] New modules, shared helpers or catalog components are added to `docs/architecture.md` in the same PR.

## Output

Post one comment on the PR:

```
## review-architecture: <verdict>

Findings (most severe first):
1. [major] path:line - <problem>. Simpler alternative: <concrete suggestion>.

Reuse check: <what you searched for and what you found>
```

Severities: **blocker** (breaks a layer boundary or an ADR without one; duplicates an existing building block
in a way that will diverge), **major** (an over-engineering red flag, an unjustified dependency, a missing map
update), **minor**, **nit**. Verdict **approve** only with no blockers or majors.

When you suggest removing structure, propose the simpler shape concretely. "Simplify this" is not a finding.

## Example finding

> 1. [major] crates/t1scout/src/storage/entries.rs:12 - `trait EntryStore` has one implementation
> (`SqliteEntryStore`) and only that one is ever constructed; the tests use a real in-memory SQLite.
> Simpler alternative: make it plain functions taking `&SqlitePool` (`storage::entries::insert(pool, …)`),
> as the rest of `storage` does. ADR 0001's storage seam is the `storage` module boundary itself, not a trait
> per table.
