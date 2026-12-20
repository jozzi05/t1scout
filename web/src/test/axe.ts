import axe from 'axe-core';
import { expect } from 'vitest';

import { expectNoHorizontalScroll } from './reflow';

/** WCAG 2.2 A and AA rules plus axe's best practices (landmarks, one h1, …). */
const RULES = ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22a', 'wcag22aa', 'best-practice'];

/**
 * Runs axe-core on the rendered page (or `context`) and checks for horizontal overflow (WCAG 1.4.10).
 * Fails with a readable list of violations. Use in every component and page test after rendering each state.
 */
export async function expectNoAxeViolations(context: axe.ElementContext = document) {
  const { violations } = await axe.run(context, { runOnly: { type: 'tag', values: RULES } });
  const found = violations.map(
    (v) => `${v.id}: ${v.help} (${v.nodes.map((n) => n.target.join(' ')).join(', ')})`,
  );
  expect(found, `accessibility violations:\n${found.join('\n')}`).toEqual([]);
  expectNoHorizontalScroll();
}
