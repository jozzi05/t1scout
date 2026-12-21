#!/usr/bin/env node
// PreToolUse hook for Bash. Stops agents from bypassing the repo's git safety nets.
// Exit code 2 blocks the tool call and shows stderr to the agent.
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { resolve } from "node:path";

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
// Lefthook honours these assignments (inline, export, env). Reads and LEFTHOOK_VERBOSE are fine.
if (/(?:^|[^A-Za-z0-9_])LEFTHOOK(?:_EXCLUDE|_SKIP|_BIN)?=/.test(cmd))
  block("skipping git hooks is not allowed.");
// Setting core.hooksPath to any value is blocked. Reads and unsets are allowed:
// `mise run setup` unsets it so git uses the default hooks dir, where lefthook installs.
if (/core\.hooksPath\s*=/i.test(cmd) || /core\.hooksPath\s+[^\s;&|]/i.test(cmd))
  block("changing core.hooksPath is not allowed (it disables the secret scan).");
const push = /\bgit\b[^|;&]*\bpush\b([^|;&]*)/.exec(cmd);
if (push && /(^|[\s:+])(main|staging)(\s|$)/.test(push[1]))
  block("pushing directly to main/staging is not allowed; open a PR from a feature branch.");

if (/\bgit\b[^|;&]*\b(commit|push)\b/.test(cmd)) {
  let hooksPath = "";
  try {
    hooksPath = execFileSync("git", ["config", "--get", "core.hooksPath"], { cwd, encoding: "utf8" }).trim();
  } catch { /* unset */ }
  const hooksInstalled = () => {
    if (hooksPath) return false;
    let commonDir = "";
    try {
      commonDir = execFileSync("git", ["rev-parse", "--git-common-dir"], { cwd, encoding: "utf8" }).trim();
    } catch {
      return false;
    }
    const hooksDir = resolve(cwd, commonDir, "hooks");
    for (const name of ["pre-commit", "pre-push", "commit-msg"]) {
      try {
        if (!readFileSync(resolve(hooksDir, name), "utf8").includes("lefthook")) return false;
      } catch {
        return false;
      }
    }
    return true;
  };
  if (!hooksInstalled())
    block("git hooks are not installed in this checkout. Run `mise run setup` first.");
  let top = "";
  try {
    top = execFileSync("git", ["rev-parse", "--show-toplevel"], { cwd, encoding: "utf8" }).trim();
  } catch {
    block("git hooks are not installed in this checkout. Run `mise run setup` first.");
  }
  if (existsSync(resolve(top, "lefthook-local.yml")) || existsSync(resolve(top, ".lefthook-local.yml")))
    block("remove the local lefthook override.");
}
process.exit(0);
