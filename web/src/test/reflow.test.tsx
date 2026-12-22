import { describe, expect, test } from 'vitest';
import { page } from 'vitest/browser';

import { Heading } from '../components/Heading/Heading';
import { Text } from '../components/Text/Text';
import { expectNoAxeViolations } from './axe';
import { expectNoHorizontalScroll } from './reflow';
import { renderWithProviders } from './render';

describe('expectNoHorizontalScroll', () => {
  test('fails on horizontally overflowing content', async () => {
    await renderWithProviders(
      <div data-testid="overflow-box" className="whitespace-nowrap">
        {'x'.repeat(400)}
      </div>,
    );

    await expect.element(page.getByTestId('overflow-box')).toBeVisible();
    expect(() => {
      expectNoHorizontalScroll();
    }).toThrow(/horizontal overflow/);
  });

  test('passes on wrapping content', async () => {
    await renderWithProviders(<Text data-testid="wrapping-text">{'word '.repeat(80)}</Text>);

    await expect.element(page.getByTestId('wrapping-text')).toBeVisible();
    expectNoHorizontalScroll();
  });

  test('is invoked by expectNoAxeViolations', async () => {
    await renderWithProviders(
      <main>
        <Heading level={1}>{'Reflow check'}</Heading>
        <div data-testid="overflow-box" className="whitespace-nowrap">
          {'x'.repeat(400)}
        </div>
      </main>,
    );

    await expect.element(page.getByTestId('overflow-box')).toBeVisible();
    await expect(expectNoAxeViolations()).rejects.toThrow(/horizontal overflow/);
  });
});
