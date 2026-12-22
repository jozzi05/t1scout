import { beforeEach, describe, expect, onTestFinished, test } from 'vitest';
import { page } from 'vitest/browser';

import { App } from './App';
import { AppPage } from './App.po';
import { expectNoAxeViolations } from './test/axe';
import { en, renderWithProviders, screenshot } from './test/render';
import { colorSchemeKey } from './theme/colorScheme';

describe('App', () => {
  beforeEach(() => {
    onTestFinished(() => {
      localStorage.removeItem(colorSchemeKey);
      delete document.documentElement.dataset.colorScheme;
    });
  });

  test('shows the home page heading and tagline inside the shell landmarks', async () => {
    await page.viewport(1280, 800);
    const { locator } = await renderWithProviders(<App />);

    const app = AppPage.find(locator);
    await app.expectAccessible();
    await app.shell.expectSidebar();
    const home = app.shell.link({ id: 'home', label: en('nav.home'), href: '/' });
    await home.expectAccessible();
    await home.expectCurrent();
    await app.expectTagline(en('app.tagline'));
    await app.expectDocumentLanguage('en');

    await expectNoAxeViolations();
    await screenshot();
  });

  test('applies and saves dark immediately, then removes the device override', async () => {
    await page.viewport(1280, 800);
    const { locator } = await renderWithProviders(<App />);
    const app = AppPage.find(locator);
    await app.expectAccessible();
    await app.shell.expectSidebar();
    const theme = app.shell.theme;
    await theme.choose('dark');
    await theme.expectOptionAccessible('dark', {
      name: en('appShell.colorScheme.dark'),
      checked: true,
    });
    expect(localStorage.getItem(colorSchemeKey)).toBe('dark');
    expect(document.documentElement.dataset.colorScheme).toBe('dark');
    await expectNoAxeViolations();
    await screenshot();
    await theme.choose('system');
    await theme.expectOptionAccessible('system', {
      name: en('appShell.colorScheme.system'),
      checked: true,
    });
    expect(localStorage.getItem(colorSchemeKey)).toBeNull();
    expect(document.documentElement.dataset.colorScheme).toBeUndefined();
    await expectNoAxeViolations();
    await screenshot();
  });
});
