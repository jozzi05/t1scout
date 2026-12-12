@AGENTS.md

## Claude Code specifics

- `.claude/settings.json` denies reading credentials, and `.claude/hooks/guard-git.mjs` blocks skipping git
  hooks and pushing to `main`/`staging`. The guard inspects the whole command text, so a command that merely
  *contains* such a string (e.g. in a heredoc) is blocked too. Write such content with the file-writing tool.
- Don't use the Agent tool's `isolation: "worktree"`: it creates worktrees inside the project. Create the
  worktree under `../t1scout-worktrees/` yourself and work there.
