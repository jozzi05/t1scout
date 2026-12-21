// Tests for guard-git.mjs. Run: mise run test:tooling
import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync, execFileSync } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const hook = join(dirname(fileURLToPath(import.meta.url)), "guard-git.mjs");

const lefthookStub = "#!/bin/sh\n# lefthook\n";

// A throwaway repo where lefthook hooks are installed, and one where they aren't.
const repo = (hooksInstalled) => {
  const dir = mkdtempSync(join(tmpdir(), "guard-git-"));
  execFileSync("git", ["init", "-q", dir]);
  if (hooksInstalled) {
    for (const name of ["pre-commit", "pre-push", "commit-msg"]) {
      writeFileSync(join(dir, ".git", "hooks", name), lefthookStub, { mode: 0o755 });
    }
  }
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
  "git config --get core.hooksPath",
  "git config --unset core.hooksPath",
  "git config unset core.hooksPath",
  "git log --oneline main..HEAD",
  "git fetch origin staging",
  "LEFTHOOK_VERBOSE=1 git commit -m 'feat: add x'",
];
const blocked = [
  ["git commit -m x --no-verify", /skipping git hooks/],
  ["git commit -nm x", /skipping git hooks/],
  ["git commit -n -m x", /skipping git hooks/],
  ["git push --no-verify origin feat/x", /skipping git hooks/],
  ["git -c core.hooksPath=/dev/null commit -m x", /core\.hooksPath/],
  ["git config core.hooksPath /tmp/empty", /core\.hooksPath/],
  ["git config core.hooksPath .githooks", /core\.hooksPath/],
  ["git push origin main", /main\/staging/],
  ["git push origin HEAD:staging", /main\/staging/],
  ["git push -f origin main", /main\/staging/],
  ["git push origin +HEAD:main", /main\/staging/],
];

const lefthookOff = ["LEFTHOOK", "LEFTHOOK_EXCLUDE", "LEFTHOOK_SKIP", "LEFTHOOK_BIN"];
for (const name of lefthookOff) {
  blocked.push(
    [`${name}=0 git commit -m x`, /skipping git hooks/],
    [`export ${name}=0; git commit -m x`, /skipping git hooks/],
    [`env ${name}=0 git commit -m x`, /skipping git hooks/],
  );
}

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

test("blocks commit when core.hooksPath is set even if lefthook files exist", () => {
  const dir = repo(true);
  execFileSync("git", ["-C", dir, "config", "core.hooksPath", "other-hooks"]);
  assert.ok(run("git commit -m 'feat: x'", dir).blocked);
});

test("blocks commit when lefthook-local.yml is in the checkout", () => {
  const dir = repo(true);
  writeFileSync(join(dir, "lefthook-local.yml"), "pre-commit:\n  skip: true\n");
  const r = run("git commit -m 'feat: x'", dir);
  assert.ok(r.blocked, `expected block, got status ${r.status}`);
  assert.match(r.stderr, /local lefthook override/);
});

test("blocks push when .lefthook-local.yml is in the checkout", () => {
  const dir = repo(true);
  writeFileSync(join(dir, ".lefthook-local.yml"), "pre-push:\n  skip: true\n");
  const r = run("git push -u origin feat/x", dir);
  assert.ok(r.blocked, `expected block, got status ${r.status}`);
  assert.match(r.stderr, /local lefthook override/);
});

test("recognises lefthook hooks via the common git dir in a worktree", () => {
  const dir = repo(true);
  execFileSync("git", ["-C", dir, "config", "user.email", "dev@example.com"]);
  execFileSync("git", ["-C", dir, "config", "user.name", "Dev"]);
  execFileSync("git", ["-C", dir, "-c", "commit.gpgsign=false", "commit", "--allow-empty", "-qm", "chore: init"]);
  const worktree = join(mkdtempSync(join(tmpdir(), "guard-git-wt-")), "wt");
  execFileSync("git", ["-C", dir, "worktree", "add", "-q", worktree]);
  const r = run("git commit -m 'feat: x'", worktree);
  assert.equal(r.status, 0, r.stderr);
});
