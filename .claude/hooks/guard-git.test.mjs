// Tests for guard-git.mjs. Run: mise run test:tooling
import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync, execFileSync } from "node:child_process";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const hook = join(dirname(fileURLToPath(import.meta.url)), "guard-git.mjs");

// A throwaway repo where hooks are installed, and one where they aren't.
const repo = (hooksInstalled) => {
  const dir = mkdtempSync(join(tmpdir(), "guard-git-"));
  execFileSync("git", ["init", "-q", dir]);
  if (hooksInstalled) execFileSync("git", ["-C", dir, "config", "core.hooksPath", ".githooks"]);
  return dir;
};
const withHooks = repo(true);
const withoutHooks = repo(false);

const run = (command, cwd = withHooks) => {
  const r = spawnSync("node", [hook], {
    input: JSON.stringify({ tool_input: { command }, cwd }),
    encoding: "utf8",
  });
  return { blocked: r.status === 2, status: r.status, stderr: r.stderr };
};

const allowed = [
  "ls -la",
  "git status",
  "git commit -m 'feat: add x'",
  "git commit --amend --no-edit",
  "git push -u origin feat/12-main-chart",
  "git push origin feat/x --force-with-lease",
  "git config core.hooksPath .githooks",
  "git config --get core.hooksPath",
  "git log --oneline main..HEAD",
  "git fetch origin staging",
];
const blocked = [
  ["git commit -m x --no-verify", /skipping git hooks/],
  ["git commit -nm x", /skipping git hooks/],
  ["git commit -n -m x", /skipping git hooks/],
  ["git push --no-verify origin feat/x", /skipping git hooks/],
  ["git -c core.hooksPath=/dev/null commit -m x", /core\.hooksPath/],
  ["git config core.hooksPath /tmp/empty", /core\.hooksPath/],
  ["git config --unset core.hooksPath", /core\.hooksPath/],
  ["git push origin main", /main\/staging/],
  ["git push origin HEAD:staging", /main\/staging/],
  ["git push -f origin main", /main\/staging/],
  ["git push origin +HEAD:main", /main\/staging/],
];

for (const cmd of allowed) {
  test(`allows: ${cmd}`, () => {
    const r = run(cmd);
    assert.equal(r.status, 0, r.stderr);
  });
}
for (const [cmd, why] of blocked) {
  test(`blocks: ${cmd}`, () => {
    const r = run(cmd);
    assert.ok(r.blocked, `expected block, got status ${r.status}`);
    assert.match(r.stderr, why);
  });
}

test("blocks commit and push when git hooks are not installed", () => {
  assert.ok(run("git commit -m 'feat: x'", withoutHooks).blocked);
  assert.ok(run("git push -u origin feat/x", withoutHooks).blocked);
  assert.equal(run("git status", withoutHooks).status, 0);
});
