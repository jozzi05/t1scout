import { expect } from 'vitest';
import { page, userEvent, type Locator } from 'vitest/browser';

import { ComponentObject, type Container } from '../../test/component-object';
import type { DisclosureHeadingLevel } from './Disclosure';

export interface DisclosureFindOptions {
  testId?: string;
  title: string;
}

export class DisclosureObject extends ComponentObject {
  constructor(
    root: Locator,
    private readonly testId: string,
    private readonly title: string,
  ) {
    super(root);
  }

  static find(
    container: Container = page,
    { testId = 'disclosure', title }: DisclosureFindOptions,
  ) {
    return new DisclosureObject(container.getByTestId(testId), testId, title);
  }

  private get heading(): Locator {
    return this.part(`${this.testId}-heading`);
  }

  private get trigger(): Locator {
    return this.part(`${this.testId}-trigger`);
  }

  private get panel(): Locator {
    return this.part(`${this.testId}-panel`);
  }

  async toggle(): Promise<void> {
    await this.trigger.click();
  }

  async pressKey(key: 'Enter' | ' '): Promise<void> {
    await userEvent.keyboard(key === 'Enter' ? '{Enter}' : ' ');
  }

  async expectAccessible(level: DisclosureHeadingLevel = 3): Promise<void> {
    // eslint-disable-next-line no-restricted-syntax -- toHaveRole cannot assert heading level; getByRole verifies the level via the accessibility tree.
    const heading = this.root.getByRole('heading', { level, name: this.title });
    await expect.element(heading).toBeVisible();
    await expect.element(heading).toHaveAttribute('data-testid', `${this.testId}-heading`);
    await expect.element(this.heading.getByTestId(`${this.testId}-trigger`)).toHaveRole('button');
    await expect.element(this.trigger).toHaveAccessibleName(this.title);
    await expect.element(this.trigger).toHaveAttribute('aria-controls');
  }

  async expectExpanded(): Promise<void> {
    await expect.element(this.trigger).toHaveAttribute('aria-expanded', 'true');
    await expect.element(this.panel).not.toHaveAttribute('hidden');
    await expect.element(this.panel).not.toHaveAttribute('aria-hidden', 'true');
    await expect.element(this.panel).toBeVisible();
    await this.expectPart(this.panel, 'group', this.title);
  }

  async expectCollapsed(): Promise<void> {
    await expect.element(this.trigger).toHaveAttribute('aria-expanded', 'false');
    await expect.element(this.panel).not.toBeVisible();
  }

  async expectPanelText(text: string): Promise<void> {
    await this.expectPartText(this.panel, text);
  }

  async expectTriggerFocused(): Promise<void> {
    await expect.element(this.trigger).toHaveFocus();
  }
}
