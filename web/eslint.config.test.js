// Guards the "no hard-coded user-visible strings" lint rule (docs/process/ui.md → i18n).
// Runs with `node --test` because ESLint runs in Node, not in the browser test runner.
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { ESLint } from 'eslint';

const eslint = new ESLint({ cwd: import.meta.dirname });

async function literalStringErrors(code) {
  const [result] = await eslint.lintText(code, { filePath: 'src/App.tsx' });
  return result.messages
    .filter((m) => m.ruleId === 'i18next/no-literal-string')
    .map((m) => m.message.split(': ')[1].split('\n')[0]);
}

test('rejects hard-coded text and user-visible attributes in JSX', async () => {
  const errors = await literalStringErrors(`
export function Probe() {
  return (
    <div>
      <button aria-label="Close" title="Close dialog" />
      <img alt="logo" src="/logo.svg" />
      <input placeholder="Search" />
      <p>Hello</p>
    </div>
  );
}
`);
  assert.deepEqual(errors, [
    'aria-label="Close"',
    'title="Close dialog"',
    'alt="logo"',
    'placeholder="Search"',
    '<p>Hello</p>',
  ]);
});

test('accepts translated text and non-visible attributes', async () => {
  const errors = await literalStringErrors(`
import { useTranslation } from 'react-i18next';
export function Probe() {
  const { t } = useTranslation();
  return (
    <main className="grid p-6" role="main" id="x" data-testid="probe">
      <button type="button" aria-label={t('app.name')}>{t('app.tagline')}</button>
    </main>
  );
}
`);
  assert.deepEqual(errors, []);
});
