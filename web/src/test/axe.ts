import axe from 'axe-core';
import { expect } from 'vitest';
import type { Locator } from 'vitest/browser';

import { expectNoHorizontalScroll } from './reflow';

/** WCAG 2.2 A and AA rules plus axe's best practices (landmarks, one h1, …). */
const RULES = ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22a', 'wcag22aa', 'best-practice'];

/**
 * Runs axe-core on the rendered page (or `context`) and checks for horizontal overflow (WCAG 1.4.10).
 * Fails with a readable list of violations. Use in every component and page test after rendering each state.
 */
export async function expectNoAxeViolations(
  context: axe.ElementContext = document,
  {
    disableRules = [],
  }: {
    /**
     * Rules to skip, each with a stated reason at the call site. Only for emulated modes axe cannot read, e.g.
     * `color-contrast` under Chromium's forced-colours emulation (docs/process/review-frontend.md).
     */
    disableRules?: readonly string[];
  } = {},
) {
  const { violations } = await axe.run(context, {
    runOnly: { type: 'tag', values: RULES },
    rules: Object.fromEntries(disableRules.map((id) => [id, { enabled: false }])),
  });
  const found = violations.map(
    (v) => `${v.id}: ${v.help} (${v.nodes.map((n) => n.target.join(' ')).join(', ')})`,
  );
  expect(found, `accessibility violations:\n${found.join('\n')}`).toEqual([]);
  expectNoHorizontalScroll();
}

/**
 * Asserts that `target` is inside an `aria-hidden="true"` or `inert` subtree.
 * Needed because Playwright's `getByRole` in Vitest browser mode still resolves buttons whose
 * ancestor is marked `inert` by React Aria's modal overlay, so `not.toBeInTheDocument()` fails.
 */
export async function expectHiddenFromAssistiveTech(target: Locator): Promise<void> {
  const element = await target.findElement();
  let current: Element | null = element;
  let hidden = false;
  while (current) {
    if (current.getAttribute('aria-hidden') === 'true' || current.hasAttribute('inert')) {
      hidden = true;
      break;
    }
    current = current.parentElement;
  }
  expect(hidden, 'expected element to have an aria-hidden="true" or inert ancestor').toBe(true);
}
