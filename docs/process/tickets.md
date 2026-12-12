# Tickets

GitHub Issues are the single source of truth for work.

## Size

One issue = one PR = roughly a day of agent work or less, and a diff a reviewer can read in one sitting.
If an issue needs "and" in its title, it's probably two issues.

## Labels

| Group | Labels |
|---|---|
| Type | `type: task`, `type: bug`, `type: spike` (research, ends in a doc), `type: docs` |
| Area | `area: api`, `area: auth`, `area: storage`, `area: realtime`, `area: ui`, `area: ui-components`, `area: i18n`, `area: migration`, `area: reports`, `area: deploy`, `area: ci`, `area: security`, `area: process` |
| State | `blocked`, `needs: maintainer` (requires the maintainer, e.g. CI workflow or settings changes) |
| Priority | `priority: high` |

## Milestones

Milestones follow the phases in the [roadmap](../roadmap.md).

## Writing a good issue

- **Goal:** what and why, in a few sentences.
- **Scope:** what's in and, explicitly, what's out.
- **Acceptance criteria:** checkable statements, each tied to a test.
- **References:** spec section in `docs/api/`, Nightscout source location, ADRs.
- **Depends on:** issues that must merge first.
