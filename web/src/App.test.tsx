import { describe, expect, test } from 'vitest';
import { page } from 'vitest/browser';

import { App } from './App';
import { expectNoAxeViolations } from './test/axe';
import { en, renderWithProviders, screenshot } from './test/render';

describe('App', () => {
  test('is a main landmark with the app name as the level-1 heading and the tagline', async () => {
    await renderWithProviders(<App />);

    await expect.element(page.getByTestId('app')).toHaveRole('main');
    const heading = page.getByTestId('app-heading');
    await expect.element(heading).toHaveRole('heading');
    await expect.element(heading).toHaveAccessibleName(en('app.name'));
    const tagline = page.getByTestId('app-tagline');
    await expect.element(tagline).toHaveRole('paragraph');
    await expect.element(tagline).toHaveTextContent(en('app.tagline'));
    expect(document.documentElement.lang).toBe('en');

    // axe also requires exactly this level-1 heading (page-has-heading-one) and the main landmark.
    await expectNoAxeViolations();
    await screenshot();
  });
});
