import { expect } from 'vitest';
import { page, type Locator } from 'vitest/browser';

import { ComponentObject, type Container } from '../../test/component-object';

export interface LinkFindOptions {
  testId?: string;
  name: string;
  href: string;
}

export class LinkObject extends ComponentObject {
  constructor(
    root: Locator,
    private readonly name: string,
    private readonly href: string,
  ) {
    super(root);
  }

  static find(container: Container = page, { testId = 'link', name, href }: LinkFindOptions) {
    return new LinkObject(container.getByTestId(testId), name, href);
  }

  async press(): Promise<void> {
    await this.root.click();
  }

  async expectAccessible(): Promise<void> {
    await expect.element(this.root).toHaveRole('link');
    await expect.element(this.root).toHaveAccessibleName(this.name);
    await expect.element(this.root).toHaveAttribute('href', this.href);
  }

  async expectCurrent(): Promise<void> {
    await expect.element(this.root).toHaveAttribute('aria-current', 'page');
  }

  async expectNotCurrent(): Promise<void> {
    await expect.element(this.root).not.toHaveAttribute('aria-current');
  }

  async expectFocused(): Promise<void> {
    await expect.element(this.root).toHaveFocus();
  }
}
