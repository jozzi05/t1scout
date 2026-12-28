import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import test from 'node:test';

// Resolve the API packages from the CLI that depends on them under pnpm.
const cli = createRequire(import.meta.resolve('@commitlint/cli'));
const { default: load } = cli('@commitlint/load');
const { default: lint } = cli('@commitlint/lint');
const { rules, parserPreset, ignores, defaultIgnores } = await load();

for (const [header, valid] of [
  ['feature: x', false],
  ['feat(API): x', false],
  ['feat(ui_chart): x', false],
  ['feat(-api): x', false],
  ['feat(): x', false],
  ['feat:  x', false],
  ['feat: '.padEnd(73, 'x'), false],
  ['feat(api): add x', true],
  ['security(auth): x', true],
  ['feat(ui/chart)!: add x', true],
  ['feat: '.padEnd(72, 'x'), true],
  ['fixup! feat(api): add x', true],
  ['squash! feat(api): add x', true],
  ["Merge branch 'staging'", true],
  ['ci(deps): bump jdx/mise-action from 5.6.2 to 5.7.0 in the actions-minor-patch group', true],
  ['build(deps): bump the npm-minor-patch group in /web with 8 updates', true],
  ['feat(deps): '.padEnd(73, 'x'), false],
  ['chore: bump '.padEnd(73, 'x'), false],
]) {
  test(`${valid ? 'accepts' : 'rejects'} ${header}`, async () => {
    const result = await lint(header, rules, {
      parserOpts: parserPreset.parserOpts,
      ignores,
      defaultIgnores,
    });
    assert.equal(result.valid, valid);
  });
}
