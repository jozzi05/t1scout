import { expect } from 'vitest';

/**
 * Checks that the page does not overflow horizontally (WCAG 1.4.10 reflow).
 * Allowed behaviour assertion: verifies layout does not require two-dimensional scrolling.
 */
export function expectNoHorizontalScroll() {
  const { scrollWidth, clientWidth } = document.documentElement;
  expect(
    scrollWidth,
    `horizontal overflow: scrollWidth (${String(scrollWidth)}) > clientWidth (${String(clientWidth)})`,
  ).toBeLessThanOrEqual(clientWidth);
}
