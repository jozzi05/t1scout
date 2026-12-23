import { beforeEach, describe, expect, onTestFinished, test, vi } from 'vitest';
import { page, userEvent } from 'vitest/browser';

import { AppPage } from './App.po';
import { expectNoAxeViolations } from './test/axe';
import { en, renderApp, screenshot } from './test/render';
import { colorSchemeKey } from './theme/colorScheme';

function nextAnimationFrame(): Promise<void> {
  return new Promise((resolve) => {
    requestAnimationFrame(() => {
      resolve();
    });
  });
}

describe('App', () => {
  beforeEach(() => {
    onTestFinished(() => {
      localStorage.removeItem(colorSchemeKey);
      delete document.documentElement.dataset.colorScheme;
    });
  });

  test('renders dashboard on / with current nav, shell landmarks and document title', async () => {
    await page.viewport(1280, 800);
    const { locator } = await renderApp({ initialPath: '/' });

    const app = AppPage.find(locator);
    await app.expectAccessible();
    await app.shell.expectSidebar();
    await app.expectPage(
      'dashboard-heading',
      en('pages.dashboard.title'),
      en('pages.dashboard.placeholder'),
    );
    await app.expectCurrentNav('dashboard');
    await app.expectDocumentTitle(
      en('pages.documentTitle', { title: en('pages.dashboard.title'), app: en('app.name') }),
    );
    await app.expectDocumentLanguage('en');

    await expectNoAxeViolations();
    await screenshot();
  });

  test.each([
    {
      path: '/treatments',
      navId: 'treatments' as const,
      headingTestId: 'treatments-heading',
      title: en('pages.treatments.title'),
      body: en('pages.treatments.placeholder'),
    },
    {
      path: '/reports',
      navId: 'reports' as const,
      headingTestId: 'reports-heading',
      title: en('pages.reports.title'),
      body: en('pages.reports.placeholder'),
    },
    {
      path: '/settings',
      navId: 'settings' as const,
      headingTestId: 'settings-heading',
      title: en('pages.settings.title'),
      body: en('pages.settings.placeholder'),
    },
  ])(
    'deep link to $path renders page heading, current nav and document title',
    async ({ path, navId, headingTestId, title, body }) => {
      await page.viewport(1280, 800);
      const { locator } = await renderApp({ initialPath: path });

      const app = AppPage.find(locator);
      await app.expectAccessible();
      await app.shell.expectSidebar();
      await app.expectPage(headingTestId, title, body);
      await app.expectCurrentNav(navId);
      await app.expectDocumentTitle(en('pages.documentTitle', { title, app: en('app.name') }));

      await expectNoAxeViolations();
      await screenshot();
    },
  );

  test('desktop sidebar click navigates client-side, moves focus to main and updates title', async () => {
    await page.viewport(1280, 800);
    const { locator } = await renderApp({ initialPath: '/' });

    const app = AppPage.find(locator);
    await app.expectAccessible();
    await app.shell.expectSidebar();
    await app.expectPage(
      'dashboard-heading',
      en('pages.dashboard.title'),
      en('pages.dashboard.placeholder'),
    );

    await app.navLink('settings').press();

    await app.expectHeadingAbsent('dashboard-heading');
    await app.expectPage(
      'settings-heading',
      en('pages.settings.title'),
      en('pages.settings.placeholder'),
    );
    await app.expectCurrentNav('settings');
    await app.expectMainFocused();
    await app.expectDocumentTitle(
      en('pages.documentTitle', { title: en('pages.settings.title'), app: en('app.name') }),
    );

    await expectNoAxeViolations();
    await screenshot();
  });

  test('phone menu link navigates, closes menu and keeps focus on main after a further animation frame', async () => {
    await page.viewport(320, 640);
    const { locator } = await renderApp({ initialPath: '/' });

    const app = AppPage.find(locator);
    await app.expectAccessible();
    await app.shell.expectPhone();
    await app.expectPage(
      'dashboard-heading',
      en('pages.dashboard.title'),
      en('pages.dashboard.placeholder'),
    );

    await app.shell.menuButton.press();
    await app.shell.expectMenuOpen();
    await app.menuNavLink('reports').expectAccessible();
    await app.menuNavLink('reports').press();

    await app.shell.menu.expectClosed();
    await app.expectPage(
      'reports-heading',
      en('pages.reports.title'),
      en('pages.reports.placeholder'),
    );
    await app.expectMainFocused();
    await nextAnimationFrame();
    await app.expectMainFocused();

    await expectNoAxeViolations();
    await screenshot();
  });

  test('browser back restores the previous page and navigation state', async () => {
    await page.viewport(1280, 800);
    const { locator, history } = await renderApp({ initialPath: '/' });

    const app = AppPage.find(locator);
    await app.expectAccessible();
    await app.expectPage(
      'dashboard-heading',
      en('pages.dashboard.title'),
      en('pages.dashboard.placeholder'),
    );

    await app.navLink('treatments').press();
    await app.expectPage(
      'treatments-heading',
      en('pages.treatments.title'),
      en('pages.treatments.placeholder'),
    );
    await app.expectCurrentNav('treatments');

    history.back();

    await app.expectPage(
      'dashboard-heading',
      en('pages.dashboard.title'),
      en('pages.dashboard.placeholder'),
    );
    await app.expectCurrentNav('dashboard');

    await expectNoAxeViolations();
    await screenshot();
  });

  test('skip link with Enter focuses main without changing path or page', async () => {
    await page.viewport(1280, 800);
    const { locator, history } = await renderApp({ initialPath: '/settings' });

    const app = AppPage.find(locator);
    await app.expectAccessible();
    await app.expectPage(
      'settings-heading',
      en('pages.settings.title'),
      en('pages.settings.placeholder'),
    );

    await userEvent.tab();
    await app.shell.expectSkipFocused();
    await userEvent.keyboard('{Enter}');

    await app.expectMainFocused();
    expect(history.location.pathname).toBe('/settings');
    await app.expectPage(
      'settings-heading',
      en('pages.settings.title'),
      en('pages.settings.placeholder'),
    );

    await expectNoAxeViolations();
    await screenshot();
  });

  test('applies and saves dark immediately, then removes the device override', async () => {
    await page.viewport(1280, 800);
    const { locator } = await renderApp({ initialPath: '/' });

    const app = AppPage.find(locator);
    await app.expectAccessible();
    await app.shell.expectSidebar();
    await app.expectPage(
      'dashboard-heading',
      en('pages.dashboard.title'),
      en('pages.dashboard.placeholder'),
    );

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

  test('unknown top-level path renders 404 inside the shell with no current navigation link', async () => {
    await page.viewport(1280, 800);
    const { locator } = await renderApp({ initialPath: '/unknown/path' });

    const app = AppPage.find(locator);
    await app.expectAccessible();
    await app.shell.expectSidebar();
    await app.notFound.expectAccessible();
    await app.expectNoCurrentNav();
    await app.expectDocumentTitle(
      en('pages.documentTitle', { title: en('notFound.title'), app: en('app.name') }),
    );

    await expectNoAxeViolations();
    await screenshot();
  });

  test('nested unknown path under a known route renders 404 with no current navigation link', async () => {
    await page.viewport(1280, 800);
    const { locator } = await renderApp({ initialPath: '/settings/x' });

    const app = AppPage.find(locator);
    await app.expectAccessible();
    await app.shell.expectSidebar();
    await app.notFound.expectAccessible();
    await app.expectNoCurrentNav();
    await app.expectDocumentTitle(
      en('pages.documentTitle', { title: en('notFound.title'), app: en('app.name') }),
    );

    await expectNoAxeViolations();
    await screenshot();
  });

  test('404 home link navigates to the dashboard, focuses main and updates title', async () => {
    await page.viewport(1280, 800);
    const { locator } = await renderApp({ initialPath: '/unknown' });

    const app = AppPage.find(locator);
    await app.expectAccessible();
    await app.notFound.expectAccessible();

    await app.notFound.goHome();

    await app.expectPage(
      'dashboard-heading',
      en('pages.dashboard.title'),
      en('pages.dashboard.placeholder'),
    );
    await app.expectCurrentNav('dashboard');
    await app.expectMainFocused();
    await app.expectDocumentTitle(
      en('pages.documentTitle', { title: en('pages.dashboard.title'), app: en('app.name') }),
    );

    await expectNoAxeViolations();
    await screenshot();
  });

  test('pending importer shows route-loading Skeleton then renders the page', async () => {
    await page.viewport(1280, 800);
    const settingsDeferred = Promise.withResolvers<typeof import('./pages/SettingsPage')>();

    const { container, locator } = await renderApp({
      initialPath: '/',
      pendingMs: 0,
      importers: {
        settings: () => settingsDeferred.promise,
      },
    });

    const app = AppPage.find(locator);
    await app.expectAccessible();
    await app.expectPage(
      'dashboard-heading',
      en('pages.dashboard.title'),
      en('pages.dashboard.placeholder'),
    );

    await app.navLink('settings').press();
    await app.loading.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();

    settingsDeferred.resolve(await import('./pages/SettingsPage'));

    await app.expectPage(
      'settings-heading',
      en('pages.settings.title'),
      en('pages.settings.placeholder'),
    );
    await expectNoAxeViolations();
    await screenshot();
  });

  test('rejecting importer shows RouteErrorFallback without raw error text and Retry calls onRenderRetry', async () => {
    await page.viewport(1280, 800);
    const onRenderRetry = vi.fn();

    const { locator } = await renderApp({
      initialPath: '/reports',
      importers: {
        reports: () => Promise.reject(new Error('render failed')),
      },
      onRenderRetry,
    });

    const app = AppPage.find(locator);
    await app.expectAccessible();
    await app.routeError.expectAccessible();
    await app.routeError.expectNoText('render failed');
    await app.expectDocumentTitleContains(en('routeError.title'));

    await app.routeError.retry();
    expect(onRenderRetry).toHaveBeenCalledOnce();

    await expectNoAxeViolations();
    await screenshot();
  });

  test('pressing Retry after a transient route error recovers the page and restores document.title', async () => {
    await page.viewport(1280, 800);
    const reportsImporter = vi
      .fn<() => Promise<typeof import('./pages/ReportsPage')>>()
      .mockRejectedValueOnce(new Error('transient failure'))
      .mockImplementation(() => import('./pages/ReportsPage'));

    const { locator } = await renderApp({
      initialPath: '/reports',
      importers: {
        reports: reportsImporter,
      },
    });

    const app = AppPage.find(locator);
    await app.expectAccessible();
    await app.routeError.expectAccessible();
    await app.expectDocumentTitle(
      en('pages.documentTitle', { title: en('routeError.title'), app: en('app.name') }),
    );

    await app.routeError.retry();

    await app.expectPage(
      'reports-heading',
      en('pages.reports.title'),
      en('pages.reports.placeholder'),
    );
    await app.expectDocumentTitle(
      en('pages.documentTitle', { title: en('pages.reports.title'), app: en('app.name') }),
    );

    await expectNoAxeViolations();
    await screenshot();
  });

  test('switching i18n language updates document.title to the active language', async () => {
    await page.viewport(1280, 800);
    const { locator, i18n } = await renderApp({ initialPath: '/settings' });

    const app = AppPage.find(locator);
    await app.expectAccessible();
    await app.expectDocumentTitle(
      i18n.t('pages.documentTitle', {
        title: i18n.t('pages.settings.title'),
        app: i18n.t('app.name'),
      }),
    );

    await i18n.changeLanguage('pl');

    await app.expectDocumentLanguage('pl');
    await app.expectDocumentTitle(
      i18n.t('pages.documentTitle', {
        title: i18n.t('pages.settings.title'),
        app: i18n.t('app.name'),
      }),
    );

    await expectNoAxeViolations();
    await screenshot();
  });

  test('rendered while already offline shows the offline alert in the status region', async () => {
    const spy = vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
    onTestFinished(() => {
      spy.mockRestore();
    });

    await page.viewport(1280, 800);
    const { locator } = await renderApp({ initialPath: '/' });

    const app = AppPage.find(locator);
    await app.expectAccessible();
    await app.shell.expectStatusRegion();
    const alert = app.shell.statusAlert('offline-alert');
    await alert.expectAccessible();
    await alert.expectRole(null);
    await alert.expectTone('warning');
    await alert.expectTitle('warning', en('offline.title'));
    await alert.expectBody(en('offline.body'));

    await expectNoAxeViolations();
    await screenshot();
  });

  test('offline event shows the offline alert in the status region', async () => {
    const spy = vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(true);
    onTestFinished(() => {
      spy.mockRestore();
    });

    await page.viewport(1280, 800);
    const { locator } = await renderApp({ initialPath: '/' });

    const app = AppPage.find(locator);
    await app.expectAccessible();
    await app.shell.expectStatusRegion();
    await app.shell.expectStatusEmpty();

    spy.mockReturnValue(false);
    window.dispatchEvent(new Event('offline'));

    const alert = app.shell.statusAlert('offline-alert');
    await alert.expectAccessible();
    await alert.expectTitle('warning', en('offline.title'));
    await alert.expectBody(en('offline.body'));

    await expectNoAxeViolations();
    await screenshot();
  });

  test('online event removes the offline alert from the status region', async () => {
    const spy = vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
    onTestFinished(() => {
      spy.mockRestore();
    });

    await page.viewport(1280, 800);
    const { locator } = await renderApp({ initialPath: '/' });

    const app = AppPage.find(locator);
    await app.expectAccessible();
    await app.shell.expectStatusRegion();
    await app.shell.statusAlert('offline-alert').expectAccessible();

    spy.mockReturnValue(true);
    window.dispatchEvent(new Event('online'));

    await app.shell.expectStatusEmpty();

    await expectNoAxeViolations();
    await screenshot();
  });

  test('offline at /: heading renders and alert is in status region', async () => {
    const spy = vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
    onTestFinished(() => {
      spy.mockRestore();
    });

    await page.viewport(1280, 800);
    const { locator } = await renderApp({ initialPath: '/' });

    const app = AppPage.find(locator);
    await app.expectAccessible();
    await app.shell.expectStatusRegion();
    await app.expectPage(
      'dashboard-heading',
      en('pages.dashboard.title'),
      en('pages.dashboard.placeholder'),
    );
    const alert = app.shell.statusAlert('offline-alert');
    await alert.expectAccessible();
    await alert.expectTitle('warning', en('offline.title'));

    await expectNoAxeViolations();
    await screenshot();
  });

  test('offline shell in Polish at 320px width has no horizontal overflow or axe violations', async () => {
    const spy = vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
    onTestFinished(() => {
      spy.mockRestore();
    });

    await page.viewport(320, 640);
    const { locator, i18n } = await renderApp({ initialPath: '/' });
    const app = AppPage.find(locator);
    await app.expectAccessible();

    await i18n.changeLanguage('pl');

    await app.expectDocumentLanguage('pl');
    await app.shell.expectStatusRegion();
    await app.expectPage(
      'dashboard-heading',
      i18n.t('pages.dashboard.title'),
      i18n.t('pages.dashboard.placeholder'),
    );
    const alert = app.shell.statusAlert('offline-alert');
    await alert.expectAccessible();
    await alert.expectBody(i18n.t('offline.body'));

    await expectNoAxeViolations();
    await screenshot();
  });
});
