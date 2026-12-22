import { expect } from 'vitest';
import { page } from 'vitest/browser';

import { HOME_LINK, REPORTS_LINK, SETTINGS_LINK, TREATMENTS_LINK, type NavId } from './app/links';
import type { AppShellNavItem } from './components/AppShell/AppShell';
import { AppShellObject } from './components/AppShell/AppShell.po';
import { SkeletonObject } from './components/Skeleton/Skeleton.po';
import { NotFoundPageObject } from './pages/NotFoundPage.po';
import { RouteErrorFallbackObject } from './pages/RouteErrorFallback.po';
import { ComponentObject, type Container } from './test/component-object';
import { en } from './test/render';

const NAV_IDS: readonly NavId[] = ['dashboard', 'treatments', 'reports', 'settings'];

function navItemFor(id: NavId): AppShellNavItem {
  switch (id) {
    case 'dashboard':
      return { id, label: en('nav.dashboard'), href: HOME_LINK.to };
    case 'treatments':
      return { id, label: en('nav.treatments'), href: TREATMENTS_LINK.to };
    case 'reports':
      return { id, label: en('nav.reports'), href: REPORTS_LINK.to };
    case 'settings':
      return { id, label: en('nav.settings'), href: SETTINGS_LINK.to };
  }
}

/** Page object for the routed `App` screen. */
export class AppPage extends ComponentObject {
  /**
   * Locates the rendered `App` root inside `container`. Pass the container when more than one may be
   * rendered; the default looks in the whole page and fails if more than one matches.
   */
  static find(container: Container = page): AppPage {
    return new AppPage(container.getByTestId('app'));
  }

  get shell() {
    return AppShellObject.find(this.root);
  }

  get notFound() {
    return NotFoundPageObject.find(this.root);
  }

  get routeError() {
    return RouteErrorFallbackObject.find(this.root);
  }

  get loading() {
    return SkeletonObject.find(this.root, { testId: 'route-loading' });
  }

  navLink(id: NavId) {
    return this.shell.link(navItemFor(id));
  }

  menuNavLink(id: NavId) {
    return this.shell.menuLink(navItemFor(id));
  }

  override async expectAccessible(): Promise<void> {
    await this.shell.expectAccessible();
  }

  async expectPage(headingTestId: string, title: string, body: string): Promise<void> {
    await this.shell.heading(title, headingTestId).expectAccessible();
    await this.shell.text(`${headingTestId}-body`).expectAccessible();
    await this.shell.text(`${headingTestId}-body`).expectText(body);
  }

  async expectHeadingAbsent(headingTestId: string): Promise<void> {
    await expect.element(this.part(headingTestId)).not.toBeInTheDocument();
  }

  async expectCurrentNav(activeId: NavId): Promise<void> {
    for (const id of NAV_IDS) {
      const link = this.navLink(id);
      await link.expectAccessible();
      if (id === activeId) {
        await link.expectCurrent();
      } else {
        await link.expectNotCurrent();
      }
    }
  }

  async expectNoCurrentNav(): Promise<void> {
    for (const id of NAV_IDS) {
      const link = this.navLink(id);
      await link.expectAccessible();
      await link.expectNotCurrent();
    }
  }

  async expectDocumentTitle(expected: string): Promise<void> {
    await expect.poll(() => document.title).toBe(expected);
  }

  async expectDocumentTitleContains(part: string): Promise<void> {
    await expect.poll(() => document.title).toContain(part);
  }

  /** Asserts the active `<html lang>` value (read from the document, not the component root). */
  async expectDocumentLanguage(lang: string): Promise<void> {
    await expect.poll(() => document.documentElement.lang).toBe(lang);
  }

  async expectMainFocused(): Promise<void> {
    await this.shell.expectMainFocused();
  }
}
