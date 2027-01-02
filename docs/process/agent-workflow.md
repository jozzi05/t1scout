# Agent workflow

How work flows through this repository. Most work is done by AI agents (Claude Code by default; instructions in `AGENTS.md`); the maintainer
(`jozzi05`) approves releases.

## Roles

| Role | Who | Does |
|---|---|---|
| Maintainer | `jozzi05` | Sets direction, owns repo settings and CI workflows, merges `staging` → `main` releases |
| Orchestrator | Main agent session | Plans and writes issues, starts implementer agents, reviews PRs, sets `review/claude` |
| Implementer | Agent in a worktree | Delivers exactly one issue as one PR |
| Bot account | `t1scout-bot` | Identity for all agent commits and PRs (write access, no admin, no workflow scope) |

## Lifecycle of a change

1. **Issue.** The orchestrator writes a small issue using the Task template, with acceptance criteria,
   references and dependencies, and labels it (see [tickets.md](tickets.md)).
2. **Worktree.** The implementer creates `../t1scout-worktrees/<branch>` from `origin/staging` and runs `mise run setup`.
3. **Implement.** Tests first where practical. Run the checks locally before pushing.
4. **PR.** Conventional Commit title, every template section filled, `Closes #<issue>`, base `staging`.
5. **Review.** The orchestrator runs the review skills (general, security, framework, API compatibility, UI)
   and posts the findings. Fixes are pushed to the same branch.
6. **Accept.** When satisfied, the orchestrator sets the `review/claude` commit status to `success` on the PR head.
7. **Merge.** GitHub auto-merge squash-merges into `staging` once CI and `review/claude` are green.
8. **Release.** The orchestrator prepares a `staging` → `main` release PR; the maintainer merges it.

## Worktrees

Kept outside the project directory so copying the project never drags along build output from many checkouts:

```
~/projects/
├── t1scout/              # main checkout (orchestrator)
└── t1scout-worktrees/    # one directory per active branch
    ├── feat-12-v1-entries/
    └── …
```

Remove a worktree after its PR merges: `git worktree remove ../t1scout-worktrees/<dir>`.
Rust build artifacts are shared through `sccache`, so a fresh worktree doesn't rebuild everything from scratch.

## Safety nets

| Layer | Catches |
|---|---|
| CI `secret-scan` job (TruffleHog) | Verified live credentials in the commits of a PR or push (made-up test values are never reported) |
| `lefthook.yml` (`pre-commit`) | Anything secret-shaped in the staged changes (TruffleHog, offline, not checked for liveness); warns only, never blocks |
| `lefthook.yml` (`commit-msg`) | Commit messages that fail the same commitlint rules as PR titles in CI |
| `.claude/hooks/guard-git.mjs` | Agents changing core.hooksPath, turning lefthook off through its environment variables or a local override, skipping hooks, pushing to `main`/`staging` |
| `.claude/settings.json` deny rules | Agents reading credentials |
| CI (planned) | Secrets, lint, tests, audits, API compatibility, PR title format |
| GitHub | Secret scanning and push protection (known provider tokens), branch rules, Dependabot |
