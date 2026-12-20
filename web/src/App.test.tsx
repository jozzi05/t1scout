import { describe, expect, test } from 'vitest';

import { App } from './App';
import { AppPage } from './App.po';
import { expectNoAxeViolations } from './test/axe';
import { en, renderWithProviders, screenshot } from './test/render';

describe('App', () => {
  test('is a main landmark with the app name as the level-1 heading and the tagline', async () => {
    await renderWithProviders(<App />);

    const app = AppPage.find();
    await app.expectAccessible();
    await expect.poll(() => app.tagline()).toBe(en('app.tagline'));
    expect(app.documentLanguage()).toBe('en');

    // axe also requires exactly this level-1 heading (page-has-heading-one) and the main landmark.
    await expectNoAxeViolations();
    await screenshot();
  });
});
