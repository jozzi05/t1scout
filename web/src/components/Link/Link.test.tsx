import { describe, expect, onTestFinished, test, vi } from 'vitest';
import { userEvent } from 'vitest/browser';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { Link } from './Link';
import { LinkObject } from './Link.po';

function resetHashAfterTest(): void {
  const initialHash = window.location.hash;
  onTestFinished(() => {
    window.history.replaceState(
      null,
      '',
      `${window.location.pathname}${window.location.search}${initialHash}`,
    );
  });
}

describe('Link', () => {
  test('inline: renders inline link accessibly without aria-current', async () => {
    const { container, locator } = await renderWithProviders(
      <Link href="#report">{en('catalog.sample.linkInline')}</Link>,
    );

    const link = LinkObject.find(locator, {
      name: en('catalog.sample.linkInline'),
      href: '#report',
    });
    await link.expectAccessible();
    await link.expectNotCurrent();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('nav: renders navigation links with only the current link marked', async () => {
    const { container, locator } = await renderWithProviders(
      <nav aria-label={en('catalog.sample.linkNavLabel')}>
        <ul className="flex flex-col gap-1">
          <li>
            <Link variant="nav" href="#dashboard" isCurrent data-testid="link-dashboard">
              {en('catalog.sample.linkNavDashboard')}
            </Link>
          </li>
          <li>
            <Link variant="nav" href="#reports" data-testid="link-reports">
              {en('catalog.sample.linkNavReports')}
            </Link>
          </li>
          <li>
            <Link variant="nav" href="#settings" data-testid="link-settings">
              {en('catalog.sample.linkNavSettings')}
            </Link>
          </li>
        </ul>
      </nav>,
    );

    const dashboard = LinkObject.find(locator, {
      testId: 'link-dashboard',
      name: en('catalog.sample.linkNavDashboard'),
      href: '#dashboard',
    });
    const reports = LinkObject.find(locator, {
      testId: 'link-reports',
      name: en('catalog.sample.linkNavReports'),
      href: '#reports',
    });
    const settings = LinkObject.find(locator, {
      testId: 'link-settings',
      name: en('catalog.sample.linkNavSettings'),
      href: '#settings',
    });

    await dashboard.expectAccessible();
    await dashboard.expectCurrent();
    await reports.expectAccessible();
    await reports.expectNotCurrent();
    await settings.expectAccessible();
    await settings.expectNotCurrent();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('focuses with Tab and calls onPress once on Enter', async () => {
    resetHashAfterTest();
    const onPress = vi.fn();
    const { container, locator } = await renderWithProviders(
      <Link href="#keyboard" onPress={onPress}>
        {en('catalog.sample.linkInline')}
      </Link>,
    );

    const link = LinkObject.find(locator, {
      name: en('catalog.sample.linkInline'),
      href: '#keyboard',
    });
    await link.expectAccessible();

    await userEvent.tab();
    await link.expectFocused();
    await userEvent.keyboard('{Enter}');

    expect(onPress).toHaveBeenCalledTimes(1);
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('calls onPress once when pressed with a pointer', async () => {
    resetHashAfterTest();
    const onPress = vi.fn();
    const { container, locator } = await renderWithProviders(
      <Link href="#pointer" onPress={onPress}>
        {en('catalog.sample.linkInline')}
      </Link>,
    );

    const link = LinkObject.find(locator, {
      name: en('catalog.sample.linkInline'),
      href: '#pointer',
    });
    await link.expectAccessible();
    await link.press();

    expect(onPress).toHaveBeenCalledTimes(1);
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('supports custom data-testid for multiple links in one container', async () => {
    const { container, locator } = await renderWithProviders(
      <div className="flex flex-col gap-2">
        <Link href="#reports" data-testid="reports-link">
          {en('catalog.sample.linkNavReports')}
        </Link>
        <Link href="#settings" data-testid="settings-link">
          {en('catalog.sample.linkNavSettings')}
        </Link>
      </div>,
    );

    const reports = LinkObject.find(locator, {
      testId: 'reports-link',
      name: en('catalog.sample.linkNavReports'),
      href: '#reports',
    });
    const settings = LinkObject.find(locator, {
      testId: 'settings-link',
      name: en('catalog.sample.linkNavSettings'),
      href: '#settings',
    });

    await reports.expectAccessible();
    await settings.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('rejects isCurrent without variant="nav" and raw aria-current at compile time', () => {
    const invalidIsCurrent = (
      // @ts-expect-error isCurrent is only allowed on variant="nav"
      <Link href="#a" isCurrent>
        {en('catalog.sample.linkInline')}
      </Link>
    );
    const invalidAriaCurrent = (
      // @ts-expect-error aria-current is omitted; use isCurrent on variant="nav"
      <Link href="#a" aria-current="page">
        {en('catalog.sample.linkInline')}
      </Link>
    );

    expect(invalidIsCurrent).toBeDefined();
    expect(invalidAriaCurrent).toBeDefined();
  });
});
