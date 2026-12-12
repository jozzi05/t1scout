# t1scout: instructions for Claude agents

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
5. **Don't edit `.github/workflows/`.** The bot token can't push workflow changes. If CI needs changing,
   write the change in the PR description (or a patch under `docs/process/pending-ci/`) for the maintainer.
6. **One issue → one branch → one small PR.** If it grows, stop and propose a split.

## Workflow

- Worktrees live **outside** the project folder: `../t1scout-worktrees/<branch-name-with-slashes-as-dashes>`.
  ```bash
  git fetch origin && git worktree add -b feat/12-v1-entries ../t1scout-worktrees/feat-12-v1-entries origin/staging
  ```
  Never use the Agent tool's built-in worktree isolation (it creates worktrees inside the project).
- Branch names: `<type>/<issue>-<slug>`. Commits and **PR titles**: Conventional Commits
  (`feat(api): …`, `fix(ui): …`); checked by `scripts/check-commit-msg.sh`.
- PR body: fill **every** section of `.github/pull_request_template.md`. It becomes the squash
  commit body on `staging`, so it's the permanent history.
- Use `gh` for issues and PRs (`gh issue view 12`, `gh pr create --base staging`).

## Code rules

- **UI: component catalog first.** Before building UI, check the catalog (`/dev/components`). Missing building
  block? Open/implement it as its own issue + PR. Features only assemble catalog components. See [docs/process/ui.md](docs/process/ui.md).
- **i18n:** every user-visible string goes through translations, with both `en` and `pl`. No hard-coded text.
- **Units:** never assume mg/dL; support mmol/L everywhere.
- **API compatibility:** behaviour must match the spec in [docs/api/](docs/api/README.md), which is backed by
  compatibility cases run against real Nightscout. Changing API behaviour means updating spec + cases.
- **Audit log:** every write, auth event, token or settings change records an audit entry.
- Keep modules small and boring; no speculative abstractions. Single-user scale: a handful of connections.

## Commands

`mise run setup` once per clone or worktree. More tasks get added to `mise.toml` as the code lands.
