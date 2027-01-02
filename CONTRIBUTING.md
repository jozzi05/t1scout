# Contributing

## Setup

1. Install [mise](https://mise.jdx.dev), then in the repo run `mise run setup`.
   Run it in each worktree to install the pinned toolchain and root dependencies and enable
   lefthook (secret scan, commitlint).
2. Docker is needed for integration and compatibility tests.
3. Web UI (`web/`): `mise run dev:web`, `mise run lint:web`, `mise run test:web`, `mise run audit:web`.
   The component tests run in headless Chromium, which needs system libraries: install them once with
   `mise exec -C web -- pnpm exec playwright install-deps chromium` (Debian/Ubuntu; it asks for sudo). Or run
   the tests in the same pinned Playwright image CI uses, with only Docker installed (Linux, macOS, Windows):
   ```bash
   mise run test:web:docker
   ```
   Its `node_modules` lives in a Docker volume, separate from your host's. Pictures of failed tests land in
   `web/test-results/` (not committed). For the pictures a UI pull request shows, run
   `mise run screenshots:web <spec…>` (see [docs/process/ui.md](docs/process/ui.md)).
4. **Before writing UI**, read [web/src/components/README.md](web/src/components/README.md): features only
   assemble catalog components.
5. Release binary with the UI inside: `mise run build` (builds `web/dist`, then `target/release/t1scout` with
   the `embed-ui` feature); check it with `mise run test:server:embedded` and `mise run test:ui:embedded`
   (CSP smoke test in headless Chromium). In development run `mise run dev:server` and `mise run dev:web`
   together: the Vite dev server forwards `/api`, `/healthz`, `/pebble` and `/socket.io` to the Rust server
   (`T1SCOUT_DEV_API` overrides its address).
6. The server needs three keys (`T1SCOUT_PEPPER`, `T1SCOUT_ENCRYPTION_KEY`, `T1SCOUT_JWT_KEY`). For
   `mise run dev:server`, create a gitignored `.env` in the repo root with the snippet from
   [docs/deploy/docker.md](docs/deploy/docker.md#quick-start-with-docker-compose); that task loads it, nothing
   else does. Don't export the keys in your shell: the tests set their own throwaway keys and ignore any you
   export.

## Branches

```
feature branch ──PR──▶ staging ──release PR──▶ main ──tag──▶ GitHub Release
```

- `staging` is the integration branch. Every change reaches it through a squash-merged PR.
- `main` only moves through release PRs from `staging`, merged by the maintainer.
- Branch names: `<type>/<issue-number>-<short-slug>`, e.g. `feat/12-v1-entries-get`.

## Tickets

Every change starts from a GitHub issue. Keep issues small: one PR, roughly a day of work or less.
If an issue grows, split it. See [docs/process/tickets.md](docs/process/tickets.md).

## Commits and PR titles: Conventional Commits

```
<type>(<optional scope>)!: <description>
```

Types: `feat`, `fix`, `docs`, `test`, `refactor`, `perf`, `build`, `ci`, `chore`, `style`, `revert`, `security`.
Add `!` for breaking changes. Keep the entire header at 72 characters or fewer. Start scopes with a
lowercase letter or digit, then use lowercase letters, digits, `/` or `-`. Put one space after `:`.

The `commit-msg` hook and CI use the same [commitlint rules](commitlint.config.mjs). Dependabot titles
(`build(deps): bump …`, `ci(deps): bump …`) skip these checks because Dependabot writes them.
**PR titles must follow the same format**, because PRs are squash-merged and the PR title becomes
the commit header on `staging`.

## Secret scan

Before each commit, the `pre-commit` hook scans the staged changes with TruffleHog, the same scanner and
version CI uses (pinned in `mise.toml`). It runs offline and takes a few seconds. It reports every match
without checking whether the value is live, and **only warns**: the commit always goes ahead. If it flags a
real secret, remove it and rotate it before you push. CI's `secret-scan` job still fails a PR on verified live
credentials.

For a made-up value that is flagged (a test fixture, a documented example):

- Prefer a `trufflehog:ignore` comment on that line.
- Otherwise add the path to [`.trufflehog-exclude-paths`](.trufflehog-exclude-paths): one regex per line,
  matched against the repo-relative path, with a `# reason: <why it is not a secret>` line directly above it.
  `mise run test:tooling` fails on an entry without a reason.
- **Every new exclusion needs the maintainer's approval.** The PR that adds one waits for their OK and says in its
  body what was flagged (detector and file, never the value) and why it is not a secret.

## Pull requests

PRs are squash-merged and **the PR description becomes the commit body**, so it's the permanent record
of the change. Fill in every section of the [template](.github/pull_request_template.md):
what, why, how, how it was tested, screenshots for UI changes, and security/privacy impact.

A PR merges into `staging` automatically once CI passes and the review check (`review/claude`) is green.

Changes are reviewed against a written standard: [review-rust.md](docs/process/review-rust.md) for Rust and
[review-frontend.md](docs/process/review-frontend.md) for the web UI. For anything non-trivial, the plan is reviewed
against it before work starts, and the code before merge.

## Dependency updates

Dependabot opens weekly version update PRs against `staging`. Read each dependency's changelog for
grouped patch and minor updates. Review major updates individually for breaking changes and migration
steps. CI must pass before merging, but passing CI never replaces review.

Security updates don't follow the weekly schedule. With Dependabot alerts and Dependabot security updates
enabled (Settings → Code security), GitHub checks dependencies against new advisories continuously and opens
a separate security update PR against `staging` as soon as a fix is available. Review and merge these first.
Alert notifications are set per account (Settings → Notifications → Dependabot alerts) and by watching the
repository with "Security alerts" selected.

## Non-negotiables

- **No secrets and no real health data in the repository.** Tests use generated data only.
  Never bypass git hooks (`--no-verify`).
- **UI is built from the component catalog.** Check [web/src/components/README.md](web/src/components/README.md)
  first; if a building block is missing, it gets its own issue and PR before any feature uses it.
  See [docs/process/ui.md](docs/process/ui.md).
- **Every user-visible string is translated** (English and Polish).
- **API behaviour matches Nightscout** as documented in [docs/api/](docs/api/README.md).
- **Native routes are documented from the handlers.** Register them with `OpenApiRouter` and
  `routes!()`, then regenerate [`docs/api/openapi.json`](docs/api/openapi.json) with
  `mise run openapi`. See [docs/process/openapi.md](docs/process/openapi.md).
