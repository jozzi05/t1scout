import { describe, test } from 'vitest';

import { App } from './App';
import { AppPage } from './App.po';
import { expectNoAxeViolations } from './test/axe';
import { en, renderWithProviders, screenshot } from './test/render';

describe('App', () => {
  test('is a main landmark with the app name as the level-1 heading and the tagline', async () => {
    const { locator } = await renderWithProviders(<App />);

    const app = AppPage.find(locator);
    await app.expectAccessible();
    await app.expectTagline(en('app.tagline'));
    await app.expectDocumentLanguage('en');

    // axe also requires exactly this level-1 heading (page-has-heading-one) and the main landmark.
    await expectNoAxeViolations();
    await screenshot();
  });
});
