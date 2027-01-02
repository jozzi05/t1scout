# t1scout: instructions for AI coding agents

This file is the single source of agent instructions, for any tool (Claude Code, Codex, Cursor, Gemini, …).
Tool-specific additions live in their own files (e.g. `CLAUDE.md`) and must not repeat what's here.

t1scout is a drop-in replacement for Nightscout (cgm-remote-monitor): same API for uploaders and
follower apps, rebuilt in **Rust (axum, sqlx, SQLite)** with a **React + Vite + TypeScript** UI embedded
in the binary. It handles **health data**: treat security and privacy as correctness.

Read before working: [CONTRIBUTING.md](CONTRIBUTING.md), [docs/process/agent-workflow.md](docs/process/agent-workflow.md),
and the ADRs in [docs/adr/](docs/adr/).

## Hard rules

1. **Never commit secrets or real health data.** Fixtures are generated. No real Nightscout URLs, tokens,
   API secrets, Mongo URIs or exports anywhere: code, tests, docs, screenshots, PR text, logs.
2. **Never bypass the git hooks** (`--no-verify`, `-n`, changing `core.hooksPath`). If a hook fails, fix the cause.
   If you believe it's a false positive, stop and report it. Don't work around it.
3. **Never push to `main` or `staging`.** Work on a feature branch in a worktree; open a PR into `staging`.
4. **Don't read credentials**: `~/.ssh`, `~/.config/gh`, `.env*`, `*.pem`. You never need them.
5. **CI changes keep the hardening.** Workflows trigger on `pull_request` and `push` only (never
   `pull_request_target`), use read-only permissions and `persist-credentials: false`, and pin actions by SHA.
6. **One issue → one branch → one small PR.** If it grows, stop and propose a split.

## Workflow

- Worktrees live **outside** the project folder: `../t1scout-worktrees/<branch-name-with-slashes-as-dashes>`.
  ```bash
  git fetch origin && git worktree add -b feat/12-v1-entries ../t1scout-worktrees/feat-12-v1-entries origin/staging
  ```
  Never let a tool create worktrees inside the project folder.
- Branch names: `<type>/<issue>-<slug>`. Commits and **PR titles**: Conventional Commits
  (`feat(api): …`, `fix(ui): …`); checked by commitlint using `commitlint.config.mjs`.
- PR body: fill **every** section of `.github/pull_request_template.md`. It becomes the squash
  commit body on `staging`, so it's the permanent history.
- Use `gh` for issues and PRs (`gh issue view 12`, `gh pr create --base staging`).
- Review standards: Rust changes follow [docs/process/review-rust.md](docs/process/review-rust.md), `web/` changes
  follow [docs/process/review-frontend.md](docs/process/review-frontend.md). Write the plan first and check it against
  the standard's design section; check the code against its code section before opening the PR.

## Code rules

- **Use what exists before writing code.** For each piece of a change, use the standard library, the framework
  (axum, tower-http, sqlx, SQLite; React, React Aria, the router, the i18n library) or a widely used, maintained
  crate or package. Check their docs first. Write custom code only when none fits, and say in the plan which
  ones were checked and why they don't fit. Handle the edge cases this product actually meets (one user's
  self-hosted server), not every case a general-purpose server would.
- **UI: component catalog first.** Check [web/src/components/README.md](web/src/components/README.md) before
  writing UI; features only assemble catalog components. Missing building block? Implement it as its own issue +
  PR. Style with theme tokens only (`web/src/styles.css`). See [docs/process/ui.md](docs/process/ui.md) and
  [ADR 0004](docs/adr/0004-frontend-stack.md).
- **Accessibility:** WCAG 2.2 AA for people with low vision, colour-vision deficiencies and screen readers.
  Interactive components build on React Aria Components; nothing is signalled by colour alone.
- **UI specs:** test behaviour, never styling; find elements by `data-testid`, assert role, accessible name and
  state on them, run `expectNoAxeViolations()`; render in English and take expected text from `en('key')`; one
  test per state rendering the component directly, no loops or branches (lint enforces it).
- **i18n:** every user-visible string goes through translations, with both `en` and `pl`. No hard-coded text.
- **Units:** never assume mg/dL; support mmol/L everywhere.
- **API compatibility:** behaviour must match the spec in [docs/api/](docs/api/README.md), which is backed by
  compatibility cases run against real Nightscout. Changing API behaviour means updating spec + cases.
- **Audit log:** every write, auth event, token or settings change records an audit entry.
- Keep modules small and boring; no speculative abstractions. Single-user scale: a handful of connections.

## Testing

Every change ships with tests that prove it, wherever a test makes sense (including tooling and scripts).

- **Prefer fast tests.** Rust unit/integration tests for server logic; API compatibility cases for API behaviour.
- **UI: component tests first.** Vitest browser-mode specs against the mocked typed API client cover
  components, pages, states and edge cases, and produce the screenshots a UI pull request shows, on demand
  (`mise run screenshots:web`).
- **End-to-end tests (Playwright, real backend) are few.** They only prove that API + frontend work together
  on a handful of key paths (sign-in, import, uploader → chart). Never use them for edge cases.
- A PR says in its Testing section what was run and what's new. Untested behaviour needs a stated reason.

## Commands

- `mise run setup`: once per clone or worktree (toolchain + git hooks).
- `mise run test:tooling`: tests for the git guard hook, commitlint config, git hooks (incl. the secret scan) and Docker volume helper.
- `mise run lint:repo`: actionlint for GitHub workflows and shellcheck for shell scripts.
- `mise run lint:web`, `mise run test:web` (or `mise run test:web:docker`), `mise run audit:web`: the web UI.
- `mise run build`: release binary with the UI embedded; then `mise run test:server:embedded` and
  `mise run test:ui:embedded` (CSP smoke test).

