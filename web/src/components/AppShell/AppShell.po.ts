import { expect } from 'vitest';
import { page, type Locator } from 'vitest/browser';

import { expectHiddenFromAssistiveTech, expectNoAxeViolations } from '../../test/axe';
import { ComponentObject, type Container } from '../../test/component-object';
import { en } from '../../test/render';
import { AlertObject } from '../Alert/Alert.po';
import { ButtonObject } from '../Button/Button.po';
import { DialogObject } from '../Dialog/Dialog.po';
import { HeadingObject } from '../Heading/Heading.po';
import { LinkObject } from '../Link/Link.po';
import { RadioGroupObject } from '../RadioGroup/RadioGroup.po';
import { TextObject } from '../Text/Text.po';
import type { AppShellNavItem } from './AppShell';

function navLink(nav: Locator, item: AppShellNavItem) {
  return LinkObject.find(nav, {
    testId: `app-shell-nav-link-${item.id}`,
    name: item.label,
    href: item.href,
  });
}

export class AppShellObject extends ComponentObject {
  static find(container: Container = page, { testId = 'app-shell' } = {}) {
    return new AppShellObject(container.getByTestId(testId), testId);
  }

  constructor(
    root: Locator,
    private readonly testId: string,
  ) {
    super(root);
  }

  private get main() {
    return this.part('app-shell-main');
  }

  private get statusRoot() {
    return this.main.getByTestId('app-shell-status');
  }

  private get nav() {
    return this.part('app-shell-nav');
  }

  private get themeRegion() {
    return this.part('app-shell-theme-region');
  }

  private get menuId() {
    return `${this.testId}-menu`;
  }

  // The dialog is portalled outside the shell. Scope its controls to that dialog.
  private get menuRoot() {
    return page.getByTestId(this.menuId);
  }

  get menu() {
    return DialogObject.find(page, { testId: this.menuId, title: en('appShell.menu') });
  }

  get menuButton() {
    return ButtonObject.find(this.root, {
      testId: 'app-shell-menu-button',
      name: en('appShell.menu'),
    });
  }

  get skipLink() {
    return LinkObject.find(this.root, {
      testId: 'app-shell-skip-link',
      href: '#main-content',
      name: en('appShell.skipToContent'),
    });
  }

  get theme() {
    return RadioGroupObject.find(this.themeRegion, {
      testId: 'app-shell-color-scheme',
      label: en('appShell.colorScheme.label'),
    });
  }

  get menuTheme() {
    return RadioGroupObject.find(this.menuRoot, {
      testId: 'app-shell-menu-color-scheme',
      label: en('appShell.colorScheme.label'),
    });
  }

  link(item: AppShellNavItem) {
    return navLink(this.nav, item);
  }

  menuLink(item: AppShellNavItem) {
    return navLink(this.menuRoot.getByTestId('app-shell-menu-nav'), item);
  }

  statusAlert(testId: string) {
    return AlertObject.find(this.statusRoot, { testId });
  }

  heading(name: string, testId = 'heading') {
    return HeadingObject.find(this.main, { name, level: 1, testId });
  }

  text(testId: string) {
    return TextObject.find(this.main, { testId });
  }

  async expectAccessible() {
    await this.expectPart(this.part('app-shell-header'), 'banner');
    await this.expectPartText(this.part('app-shell-brand'), en('app.name'));
    await this.expectPart(this.main, 'main');
    await this.skipLink.expectAccessible();
  }

  /** The status region is a `status` live region and the first thing inside `main`. */
  async expectStatusRegion() {
    await this.expectPart(this.statusRoot, 'status');
    const main = await this.main.findElement();
    const status = await this.statusRoot.findElement();
    await expect.poll(() => main.firstElementChild === status).toBe(true);
  }

  async expectStatusEmpty() {
    await expect.element(this.statusRoot).toBeEmptyDOMElement();
  }

  // Only for the DOM-identity check.
  async captureStatusNode(): Promise<Element> {
    return this.statusRoot.findElement();
  }

  async expectStatusSameNode(node: Element): Promise<void> {
    const current = await this.statusRoot.findElement();
    expect(current).toBe(node);
  }

  async expectSidebar() {
    await expect.element(this.nav).toBeVisible();
    await this.expectPart(this.nav, 'navigation', en('appShell.navLabel'));
    await expect.element(this.themeRegion).toBeVisible();
    await this.expectPart(this.themeRegion, 'region', en('appShell.colorScheme.label'));
    await this.theme.expectAccessible();
    await expect.element(this.part('app-shell-menu-button')).not.toBeVisible();
  }

  async expectPhone() {
    await expect.element(this.nav).not.toBeVisible();
    await expect.element(this.themeRegion).not.toBeVisible();
    await this.menuButton.expectAccessible();
    await this.menuButton.expectInViewport();
    await this.menuButton.expectExpanded(false);
  }

  async expectMenuOpen() {
    await this.menu.expectOpen();
    await this.menu.expectFocused();
    await expectHiddenFromAssistiveTech(this.main);
    await this.menuButton.expectExpanded(true);
    await this.expectPart(
      this.menuRoot.getByTestId('app-shell-menu-nav'),
      'navigation',
      en('appShell.navLabel'),
    );
    await this.menuTheme.expectAccessible();
  }

  async expectMenuAccessible() {
    // The background main and h1 are inert while the dialog is open.
    await expectNoAxeViolations(await this.menuRoot.findElement());
  }

  async expectSkipFocused() {
    await this.skipLink.expectFocused();
    await expect.element(this.part('app-shell-skip-link')).toBeInViewport();
  }

  async expectMainFocused() {
    await expect.element(this.main).toHaveFocus();
  }
}
