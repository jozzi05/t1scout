#!/usr/bin/env node
// PreToolUse hook for Bash. Stops agents from bypassing the repo's git safety nets.
// Exit code 2 blocks the tool call and shows stderr to the agent.
import { execFileSync } from "node:child_process";

let raw = "";
for await (const chunk of process.stdin) raw += chunk;
const input = JSON.parse(raw || "{}");
const cmd = input?.tool_input?.command ?? "";
const cwd = input?.cwd ?? process.cwd();

const block = (why) => {
  process.stderr.write(`Blocked by .claude/hooks/guard-git.mjs: ${why}\n`);
  process.exit(2);
};

if (!/\bgit\b/.test(cmd)) process.exit(0);

if (/--no-verify\b/.test(cmd) || /\bgit\b[^|;&]*\bcommit\b[^|;&]*\s-[a-zA-Z]*n[a-zA-Z]*\b/.test(cmd))
  block("skipping git hooks (--no-verify / -n) is not allowed; fix what the hook reports instead.");
// Only `git config core.hooksPath .githooks` (what `mise run setup` does) is allowed.
// Reads (`git config --get core.hooksPath`) are fine.
const setsOtherHooksPath = /core\.hooksPath(?:\s+|=)(?!\.githooks(?:\s|$|[;&|]))[^\s;&|]/i.test(cmd);
if (setsOtherHooksPath || /--unset[^|;&]*core\.hooksPath/i.test(cmd))
  block("changing core.hooksPath away from .githooks is not allowed (it disables the secret scan).");
const push = /\bgit\b[^|;&]*\bpush\b([^|;&]*)/.exec(cmd);
if (push && /(^|[\s:+])(main|staging)(\s|$)/.test(push[1]))
  block("pushing directly to main/staging is not allowed; open a PR from a feature branch.");

if (/\bgit\b[^|;&]*\b(commit|push)\b/.test(cmd)) {
  let hooksPath = "";
  try {
    hooksPath = execFileSync("git", ["config", "--get", "core.hooksPath"], { cwd, encoding: "utf8" }).trim();
  } catch { /* unset */ }
  if (hooksPath !== ".githooks")
    block("git hooks are not installed in this checkout. Run `mise run setup` first.");
}
process.exit(0);
