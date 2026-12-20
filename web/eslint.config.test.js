// Guards the lint rules that the UI conventions rely on (docs/adr/0004-frontend-stack.md):
// no hard-coded user-visible strings, styling only through theme tokens, no inline styles, no raw HTML.
// Each rule is proven in both directions, so loosening it fails a test.
// Runs with `node --test` because ESLint runs in Node, not in the browser test runner.
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { ESLint } from 'eslint';

const eslint = new ESLint({ cwd: import.meta.dirname });

/**
 * Lints `code` as if it were a component file (or a spec) and returns `[ruleId, message]` for every
 * problem. The path must belong to the TypeScript project; the content is what's linted.
 */
async function lint(code, filePath = 'src/App.tsx') {
  const [result] = await eslint.lintText(code, { filePath });
  const unlinted = result.messages.filter((m) => m.fatal || m.ruleId === null);
  assert.equal(
    unlinted.length,
    0,
    `Expected ${filePath} to be linted cleanly, got ${JSON.stringify(unlinted)}`,
  );
  return result.messages.map((m) => [m.ruleId, m.message]);
}

async function literalStringErrors(code) {
  return (await lint(code))
    .filter(([rule]) => rule === 'i18next/no-literal-string')
    .map(([, message]) => message.split(': ')[1].split('\n')[0]);
}

/** Problems reported for a single `className`, excluding the literal-string rule. */
async function classErrors(className, filePath = 'src/App.tsx') {
  const messages = await lint(
    `export const Probe = () => <div className="${className}" />;\n`,
    filePath,
  );
  return messages.filter(([rule]) => rule?.startsWith('better-tailwindcss/'));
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

for (const [className, why] of [
  ['bg-blue-500', 'palette colour'],
  ['text-white', 'palette colour'],
  ['rounded-3xl', 'radius not in the theme'],
  ['shadow-2xl', 'shadow not in the theme'],
  ['text-4xl', 'text size not in the theme'],
  ['font-bold', 'font weight not in the theme'],
  ['p-[7px]', 'arbitrary value'],
  ['bg-[#fff]', 'arbitrary colour'],
  ['hover:text-[13px]', 'arbitrary value behind a variant'],
  ['[color:red]', 'arbitrary property'],
  ['bg-(--color-primary)', 'CSS variable shorthand'],
]) {
  test(`rejects ${className} (${why})`, async () => {
    const errors = await classErrors(className);
    assert.equal(errors.length, 1, JSON.stringify(errors));
  });
}

test('accepts theme token utilities', async () => {
  // One class at a time: several colour classes on one element would (rightly) conflict.
  const tokenClasses = [
    'bg-surface',
    'bg-surface-raised',
    'text-on-surface',
    'text-muted',
    'border-border',
    'bg-primary/90',
    'text-on-primary',
    'hover:bg-secondary',
    'bg-accent',
    'focus-visible:outline-focus-ring',
    'bg-danger',
    'text-on-warning',
    'text-glucose-in-range',
    'text-stale',
    'rounded-md',
    'rounded-full',
    'shadow-sm',
    'shadow-lg',
    'font-body',
    'font-semibold',
    'text-sm',
    'text-3xl',
    'p-4',
    'md:p-6',
    'dark:border-border',
  ];
  const errors = await Promise.all(tokenClasses.map((className) => classErrors(className)));
  assert.deepEqual(errors.flat(), []);
});

test('rejects inaccessible markup (jsx-a11y)', async () => {
  const rules = (
    await lint(`
export const Probe = ({ onPick }: { onPick: () => void }) => (
  <div>
    <img src="/chart.png" />
    <div onClick={onPick} />
    <a href="#">x</a>
  </div>
);
`)
  )
    .map(([rule]) => rule)
    .filter((rule) => rule?.startsWith('jsx-a11y-x/'));
  for (const expected of [
    'jsx-a11y-x/alt-text',
    'jsx-a11y-x/click-events-have-key-events',
    'jsx-a11y-x/no-static-element-interactions',
    'jsx-a11y-x/anchor-is-valid',
  ]) {
    assert.ok(rules.includes(expected), `${expected} in ${JSON.stringify(rules)}`);
  }
});

test('accepts accessible markup (jsx-a11y)', async () => {
  const errors = (
    await lint(`
import { useTranslation } from 'react-i18next';
export function Probe({ onPick }: { onPick: () => void }) {
  const { t } = useTranslation();
  return (
    <main>
      <img src="/chart.png" alt={t('app.name')} />
      <button type="button" onClick={onPick}>{t('app.tagline')}</button>
    </main>
  );
}
`)
  ).filter(([rule]) => rule?.startsWith('jsx-a11y-x/'));
  assert.deepEqual(errors, []);
});

test('rejects inline styles and raw HTML', async () => {
  const errors = (
    await lint(`
export const Probe = () => (
  <div style={{ color: 'red' }}>
    <p dangerouslySetInnerHTML={{ __html: '<b>x</b>' }} />
  </div>
);
`)
  ).filter(([rule]) => rule === 'no-restricted-syntax');
  assert.deepEqual(
    errors.map(([, message]) => message.split(':')[0]),
    ['No inline styles', 'No raw HTML'],
  );
});

const SPEC = 'src/App.test.tsx';
const PAGE_OBJECT = 'src/App.po.ts';

test('lint helper fails on fatal or ruleless messages', async () => {
  await assert.rejects(() => lint('export const broken = ;\n', 'src/App.tsx'));
  await assert.rejects(() => lint('export const ignored = 1;\n', 'dist/ignored.ts'));
});

test('rejects CSS, text and role locators in specs', async () => {
  const errors = (
    await lint(
      `
import { page } from 'vitest/browser';
export async function probe(container: HTMLElement) {
  container.querySelector('.title');
  document.querySelectorAll('h1');
  container.matches('.title');
  page.getByRole('button');
  page.getByText('Save');
  page.getByLabelText('Name');
  page.elementLocator(container);
}
`,
      SPEC,
    )
  ).filter(([rule]) => rule === 'no-restricted-syntax');
  assert.equal(errors.length, 7, JSON.stringify(errors));
});

test('rejects getByTestId calls in specs', async () => {
  const errors = (
    await lint(
      `
import { page } from 'vitest/browser';
export function probe(screen: { getByTestId: (id: string) => void }, getByTestId: (id: string) => void) {
  page.getByTestId('app');
  screen.getByTestId('app');
  getByTestId('app');
  page['getByTestId']('app');
}
`,
      SPEC,
    )
  ).filter(([rule]) => rule === 'no-restricted-syntax');
  assert.equal(errors.length, 4, JSON.stringify(errors));
  for (const [, message] of errors) {
    assert.match(message, /<Name>\.po\.ts/);
    assert.match(message, /web\/src\/test\/component-object\.ts/);
  }
});

test('accepts test-id locators in page objects', async () => {
  const errors = (
    await lint(
      `
import { expect } from 'vitest';
import { page } from 'vitest/browser';
import type { Locator } from 'vitest/browser';
export async function probe(root: Locator) {
  const heading = page.getByTestId('app-heading');
  root.getByTestId('app-tagline');
  await expect.element(heading).toHaveRole('heading');
}
`,
      PAGE_OBJECT,
    )
  ).filter(([rule]) => rule === 'no-restricted-syntax');
  assert.deepEqual(errors, []);
});

test('accepts test-id locators in src/test helper specs', async () => {
  const errors = (
    await lint(
      `
import { page } from 'vitest/browser';
export function probe() {
  page.getByTestId('probe');
}
`,
      'src/test/axe.test.tsx',
    )
  ).filter(([rule]) => rule === 'no-restricted-syntax');
  assert.deepEqual(errors, []);
});

test('still rejects style assertions and role/text locators in page objects', async () => {
  const errors = (
    await lint(
      `
import { expect } from 'vitest';
import { page } from 'vitest/browser';
import type { Locator } from 'vitest/browser';
export async function probe(el: Locator) {
  await expect.element(el).toHaveClass('bg-primary');
  page.getByRole('button');
  page.getByText('Save');
}
`,
      PAGE_OBJECT,
    )
  ).filter(([rule]) => rule === 'no-restricted-syntax');
  assert.equal(errors.length, 3, JSON.stringify(errors));
});

test('still rejects inline styles in specs', async () => {
  const errors = (
    await lint(`export const Probe = () => <div style={{ color: 'red' }} />;`, SPEC)
  ).filter(([rule]) => rule === 'no-restricted-syntax');
  assert.equal(errors.length, 1);
});

const STYLE_MSG = 'UI tests check behaviour, not styling (docs/process/review-frontend.md).';

for (const [snippet, label] of [
  ["await expect.element(el).toHaveClass('bg-primary');", 'toHaveClass'],
  ["await expect.element(el).toHaveStyle({ color: 'red' });", 'toHaveStyle'],
  ['await expect.element(el).toMatchScreenshot();', 'toMatchScreenshot'],
  ['expect(el).toMatchSnapshot();', 'toMatchSnapshot'],
  ['expect(el).toMatchInlineSnapshot();', 'toMatchInlineSnapshot'],
  ['getComputedStyle(node);', 'bare getComputedStyle'],
  ['window.getComputedStyle(node);', 'window.getComputedStyle'],
  ["await expect.element(el).toHaveAttribute('class', 'bg-primary');", "toHaveAttribute('class')"],
  ["await expect.element(el).toHaveAttribute('style', 'color: red');", "toHaveAttribute('style')"],
  ['await expect.element(el).toHaveAttribute(`class`, "bg-primary");', 'toHaveAttribute(`class`)'],
  ["node.getAttribute('class');", "getAttribute('class')"],
  ['node.getAttribute(`style`);', 'getAttribute(`style`)'],
  ["node.hasAttribute('class');", "hasAttribute('class')"],
  ['node.hasAttribute(`style`);', 'hasAttribute(`style`)'],
  ["node.getAttributeNode('class');", "getAttributeNode('class')"],
  ['node.getAttributeNode(`style`);', 'getAttributeNode(`style`)'],
  ['void node.className;', '.className'],
  ['void node.classList;', '.classList'],
  ['void node.style;', '.style'],
  ["void node['className'];", "['className']"],
  ["void node['classList'];", "['classList']"],
  ["void node['style'];", "['style']"],
]) {
  test(`rejects style assertion ${label} in specs`, async () => {
    const errors = (
      await lint(
        `
import { expect } from 'vitest';
import type { Locator } from 'vitest/browser';
export async function probe(el: Locator, node: HTMLElement) {
  ${snippet}
}
`,
        SPEC,
      )
    ).filter(([rule]) => rule === 'no-restricted-syntax');
    assert.deepEqual(
      errors.map(([, message]) => message),
      [STYLE_MSG],
    );
  });
}

test('accepts behaviour assertions in specs', async () => {
  const errors = (
    await lint(
      `
import { expect } from 'vitest';
import type { Locator } from 'vitest/browser';
export async function probe(el: Locator) {
  await expect.element(el).toHaveRole('button');
  await expect.element(el).toHaveAttribute('aria-pressed', 'true');
  expect(document.documentElement.scrollWidth).toBeLessThanOrEqual(
    document.documentElement.clientWidth,
  );
}
`,
      SPEC,
    )
  ).filter(([rule]) => rule === 'no-restricted-syntax');
  assert.deepEqual(errors, []);
});

test('rejects style assertions and DOM locators in src/test helpers', async () => {
  const errors = (
    await lint(
      `
export function probe(node: HTMLElement) {
  void node.className;
  node.querySelector('.title');
}
`,
      'src/test/axe.ts',
    )
  ).filter(([rule]) => rule === 'no-restricted-syntax');
  assert.equal(errors.length, 2, JSON.stringify(errors));
});

test('rejects unknown Tailwind classes in *Classes maps in .ts files', async () => {
  const errors = (
    await lint(`export const toneClasses = { low: 'bg-blue-500' };\n`, 'src/i18n/index.ts')
  ).filter(([rule]) => rule?.startsWith('better-tailwindcss/'));
  assert.equal(errors.length, 1, JSON.stringify(errors));
});

test('accepts theme token classes in *Classes maps in .ts files', async () => {
  const errors = (
    await lint(`export const toneClasses = { low: 'bg-glucose-low' };\n`, 'src/i18n/index.ts')
  ).filter(([rule]) => rule?.startsWith('better-tailwindcss/'));
  assert.deepEqual(errors, []);
});

test('documents gap: class maps not named *Classes/*ClassNames are unchecked', async () => {
  const errors = (
    await lint(`export const toneMap = { low: 'bg-blue-500' };\n`, 'src/i18n/index.ts')
  ).filter(([rule]) => rule?.startsWith('better-tailwindcss/'));
  assert.deepEqual(errors, []);
});

for (const className of ['data-pressed:bg-primary', 'data-focus-visible:outline-focus-ring']) {
  test(`accepts React Aria bare data variant ${className}`, async () => {
    const errors = await classErrors(className);
    assert.deepEqual(errors, []);
  });
}

for (const className of ['data-[pressed]:bg-primary', 'aria-[invalid=true]:text-danger']) {
  test(`rejects bracket state variant ${className}`, async () => {
    const errors = await classErrors(className);
    assert.ok(errors.length >= 1, JSON.stringify(errors));
  });
}
