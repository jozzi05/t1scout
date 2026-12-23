import { beforeEach, expect, onTestFinished, test, vi } from 'vitest';
import { page, userEvent } from 'vitest/browser';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { Alert } from '../Alert/Alert';
import { Heading } from '../Heading/Heading';
import { Text } from '../Text/Text';
import { AppShell, type AppShellProps } from './AppShell';
import { AppShellObject } from './AppShell.po';

const dashboard = {
  id: 'dashboard',
  label: en('catalog.sample.linkNavDashboard'),
  href: '#dashboard',
};
const reports = { id: 'reports', label: en('catalog.sample.linkNavReports'), href: '#reports' };
const treatments = {
  id: 'treatments',
  label: en('catalog.sample.navTreatments'),
  href: '#treatments',
};
const settings = { id: 'settings', label: en('catalog.sample.linkNavSettings'), href: '#settings' };
const props = {
  navItems: [dashboard, reports, treatments, settings],
  colorScheme: 'system',
  onColorSchemeChange: vi.fn(),
  children: (
    <>
      <Heading level={1}>{dashboard.label}</Heading>
      <Text>{en('catalog.sample.shellPageBody')}</Text>
    </>
  ),
} satisfies AppShellProps;

beforeEach(() => {
  onTestFinished(() => {
    history.replaceState(null, '', location.pathname + location.search);
  });
});

// Viewport changes persist within a file, so each test starts with its own size.
test('system: desktop landmarks, current page and device preference', async () => {
  await page.viewport(1280, 800);
  await renderWithProviders(<AppShell {...props} currentNavId="dashboard" />);
  const shell = AppShellObject.find();
  await shell.expectAccessible();
  await shell.heading(dashboard.label).expectAccessible();
  await shell.expectSidebar();
  await shell.link(dashboard).expectAccessible();
  await shell.link(dashboard).expectCurrent();
  await shell.link(reports).expectAccessible();
  await shell.link(reports).expectNotCurrent();
  await shell.link(treatments).expectAccessible();
  await shell.link(treatments).expectNotCurrent();
  await shell.link(settings).expectAccessible();
  await shell.link(settings).expectNotCurrent();
  await shell.theme.expectOptionAccessible('system', {
    name: en('appShell.colorScheme.system'),
    checked: true,
  });
  await expectNoAxeViolations();
  await screenshot();
});

test.each([
  { width: 320, height: 640 },
  { width: 1280, height: 800 },
])('light: page at $width by $height', async ({ width, height }) => {
  await page.viewport(width, height);
  await renderWithProviders(<AppShell {...props} currentNavId="dashboard" colorScheme="light" />);
  const shell = AppShellObject.find();
  await shell.expectAccessible();
  await shell.heading(dashboard.label).expectAccessible();
  await expectNoAxeViolations();
  await screenshot();
});

test.each([
  { width: 320, height: 640 },
  { width: 1280, height: 800 },
])('dark: page at $width by $height', async ({ width, height }) => {
  await page.viewport(width, height);
  await renderWithProviders(<AppShell {...props} currentNavId="dashboard" colorScheme="dark" />);
  const shell = AppShellObject.find();
  await shell.expectAccessible();
  await shell.heading(dashboard.label).expectAccessible();
  await expectNoAxeViolations();
  await screenshot();
});

test('desktop shows the selected dark preference', async () => {
  await page.viewport(1280, 800);
  await renderWithProviders(<AppShell {...props} colorScheme="dark" />);
  const shell = AppShellObject.find();
  await shell.expectSidebar();
  await shell.theme.expectOptionAccessible('dark', {
    name: en('appShell.colorScheme.dark'),
    checked: true,
  });
  await expectNoAxeViolations();
  await screenshot();
});

test('no-current: a page outside navigation has no current link', async () => {
  await page.viewport(1280, 800);
  await renderWithProviders(<AppShell {...props} />);
  const shell = AppShellObject.find();
  await shell.expectSidebar();
  await shell.link(dashboard).expectAccessible();
  await shell.link(dashboard).expectNotCurrent();
  await shell.link(reports).expectAccessible();
  await shell.link(reports).expectNotCurrent();
  await shell.link(treatments).expectAccessible();
  await shell.link(treatments).expectNotCurrent();
  await shell.link(settings).expectAccessible();
  await shell.link(settings).expectNotCurrent();
  await expectNoAxeViolations();
  await screenshot();
});

test('phone exposes the menu button instead of the sidebar', async () => {
  await page.viewport(320, 640);
  await renderWithProviders(<AppShell {...props} />);
  const shell = AppShellObject.find();
  await shell.expectAccessible();
  await shell.expectPhone();
  await shell.menu.expectClosed();
  await expectNoAxeViolations();
  await screenshot();
});

test('phone menu opens by keyboard and restores focus on Escape, outside press and Close', async () => {
  await page.viewport(320, 640);
  await renderWithProviders(<AppShell {...props} currentNavId="dashboard" />);
  const shell = AppShellObject.find();
  await shell.expectPhone();
  await userEvent.tab();
  await userEvent.tab();
  await shell.menuButton.expectFocused();
  await userEvent.keyboard('{Enter}');
  await shell.expectMenuOpen();
  await shell.menuLink(dashboard).expectAccessible();
  await shell.menuLink(dashboard).expectCurrent();
  await shell.menuTheme.expectOptionAccessible('system', {
    name: en('appShell.colorScheme.system'),
    checked: true,
  });
  await shell.expectMenuAccessible();
  await screenshot();
  await shell.menu.pressEscape();
  await shell.menu.expectClosed();
  await shell.menuButton.expectFocused();
  await shell.menuButton.press();
  await shell.menu.expectOpen();
  await shell.menu.pressOutside();
  await shell.menu.expectClosed();
  await shell.menuButton.expectFocused();
  await shell.menuButton.press();
  const close = shell.menu.action('app-shell-menu-close', en('appShell.closeMenu'));
  await close.expectAccessible();
  await close.press();
  await shell.menu.expectClosed();
  await shell.menuButton.expectFocused();
  await shell.expectPhone();
  await expectNoAxeViolations();
});

test('following a phone navigation link dismisses the menu', async () => {
  await page.viewport(320, 640);
  await renderWithProviders(<AppShell {...props} />);
  const shell = AppShellObject.find();
  await shell.expectPhone();
  await shell.menuButton.press();
  await shell.expectMenuOpen();
  await shell.menuLink(reports).expectAccessible();
  await shell.menuLink(reports).press();
  await shell.menu.expectClosed();
  await expect.poll(() => location.hash).toBe(reports.href);
  await expectNoAxeViolations();
  await screenshot();
});

test('resizing an open phone menu to desktop closes it and exposes the sidebar', async () => {
  await page.viewport(320, 640);
  await renderWithProviders(<AppShell {...props} />);
  const shell = AppShellObject.find();
  await shell.expectPhone();
  await shell.menuButton.press();
  await shell.expectMenuOpen();
  await page.viewport(1280, 800);
  await shell.menu.expectClosed();
  await shell.expectSidebar();
  await expectNoAxeViolations();
  await screenshot();
  await page.viewport(320, 640);
  await shell.expectPhone();
  await shell.menu.expectClosed();
});

test('desktop Tab moves directly from the skip link to navigation', async () => {
  await page.viewport(1280, 800);
  await renderWithProviders(<AppShell {...props} />);
  const shell = AppShellObject.find();
  await shell.expectAccessible();
  await shell.expectSidebar();
  await userEvent.tab();
  await shell.expectSkipFocused();
  await userEvent.tab();
  await shell.link(dashboard).expectAccessible();
  await shell.link(dashboard).expectFocused();
  await expectNoAxeViolations();
  await screenshot();
});

test('first Tab reveals the skip link and Enter focuses main on phone', async () => {
  await page.viewport(320, 640);
  await renderWithProviders(<AppShell {...props} />);
  const shell = AppShellObject.find();
  await shell.expectAccessible();
  await userEvent.tab();
  await shell.expectSkipFocused();
  await expectNoAxeViolations();
  await screenshot();
  await userEvent.keyboard('{Enter}');
  await shell.expectMainFocused();
});

test('phone menu theme choice sends the selected preference and stays open', async () => {
  await page.viewport(320, 640);
  const change = vi.fn();
  await renderWithProviders(
    <AppShell {...props} colorScheme="light" onColorSchemeChange={change} />,
  );
  const shell = AppShellObject.find();
  await shell.expectPhone();
  await shell.menuButton.press();
  await shell.expectMenuOpen();
  await shell.menuTheme.expectOptionAccessible('light', {
    name: en('appShell.colorScheme.light'),
    checked: true,
  });
  await shell.menuTheme.expectOptionAccessible('dark', {
    name: en('appShell.colorScheme.dark'),
    checked: false,
  });
  await shell.menuTheme.choose('dark');
  expect(change).toHaveBeenCalledExactlyOnceWith('dark');
  await shell.menu.expectOpen();
  await expectNoAxeViolations();
  await screenshot();
});

test('desktop theme choice sends the selected preference on click and arrow key', async () => {
  await page.viewport(1280, 800);
  const change = vi.fn();
  await renderWithProviders(
    <AppShell {...props} colorScheme="light" onColorSchemeChange={change} />,
  );
  const shell = AppShellObject.find();
  await shell.expectSidebar();
  await shell.theme.expectOptionAccessible('light', {
    name: en('appShell.colorScheme.light'),
    checked: true,
  });
  await shell.theme.expectOptionAccessible('dark', {
    name: en('appShell.colorScheme.dark'),
    checked: false,
  });
  await shell.theme.choose('dark');
  expect(change).toHaveBeenCalledExactlyOnceWith('dark');
  await shell.theme.choose('light');
  await shell.theme.expectOptionFocused('light');
  change.mockClear();
  await shell.theme.pressKey('{ArrowDown}');
  expect(change).toHaveBeenCalledExactlyOnceWith('dark');
  await expectNoAxeViolations();
  await screenshot();
});

test('with-status: the status region comes first in main and holds the alert', async () => {
  await page.viewport(1280, 800);
  await renderWithProviders(
    <AppShell
      {...props}
      currentNavId="dashboard"
      status={
        <Alert
          tone="warning"
          data-testid="app-shell-status-alert"
          title={en('catalog.sample.shellStatusTitle')}
        >
          {en('catalog.sample.shellStatusBody')}
        </Alert>
      }
    />,
  );
  const shell = AppShellObject.find();
  await shell.expectAccessible();
  await shell.expectStatusRegion();
  await shell.heading(dashboard.label).expectAccessible();
  const alert = shell.statusAlert('app-shell-status-alert');
  await alert.expectAccessible();
  await alert.expectRole(null);
  await alert.expectTone('warning');
  await alert.expectTitle('warning', en('catalog.sample.shellStatusTitle'));
  await alert.expectBody(en('catalog.sample.shellStatusBody'));
  await expectNoAxeViolations();
  await screenshot();
});

test('without-status: the empty status region is still present', async () => {
  await page.viewport(1280, 800);
  await renderWithProviders(<AppShell {...props} currentNavId="dashboard" />);
  const shell = AppShellObject.find();
  await shell.expectAccessible();
  await shell.expectStatusRegion();
  await shell.expectStatusEmpty();
  await shell.heading(dashboard.label).expectAccessible();
  await expectNoAxeViolations();
  await screenshot();
});

test('status region keeps the same DOM node across a rerender from empty to an Alert', async () => {
  await page.viewport(1280, 800);
  const { rerender } = await renderWithProviders(<AppShell {...props} currentNavId="dashboard" />);
  const shell = AppShellObject.find();
  await shell.expectStatusRegion();
  await shell.expectStatusEmpty();
  const initialNode = await shell.captureStatusNode();

  await rerender(
    <AppShell
      {...props}
      currentNavId="dashboard"
      status={
        <Alert
          tone="warning"
          data-testid="app-shell-status-alert"
          title={en('catalog.sample.shellStatusTitle')}
        >
          {en('catalog.sample.shellStatusBody')}
        </Alert>
      }
    />,
  );

  await shell.expectStatusRegion();
  await shell.expectStatusSameNode(initialNode);
  const alert = shell.statusAlert('app-shell-status-alert');
  await alert.expectAccessible();
  await alert.expectTitle('warning', en('catalog.sample.shellStatusTitle'));
  await expectNoAxeViolations();
});
