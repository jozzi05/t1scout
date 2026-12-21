import { expect } from 'vitest';
import { page, type Locator } from 'vitest/browser';

import { ComponentObject, type Container } from '../../test/component-object';

export interface BadgeFindOptions {
  testId?: string;
  labelled?: boolean;
}

export class BadgeObject extends ComponentObject {
  constructor(
    root: Locator,
    private readonly labelled: boolean,
  ) {
    super(root);
  }

  static find(
    container: Container = page,
    { testId = 'badge', labelled = false }: BadgeFindOptions = {},
  ) {
    return new BadgeObject(container.getByTestId(testId), labelled);
  }

  async expectAccessible(): Promise<void> {
    await expect.element(this.root).toBeInTheDocument();
  }

  /**
   * With a label, `text` is the caller-translated label read by assistive technology.
   * Without a label, `text` is the visible content of the badge.
   */
  async expectAccessibleText(text: string): Promise<void> {
    if (this.labelled) {
      await this.expectPartText(this.part('badge-label'), text);
      await expect.element(this.part('badge-count')).toHaveAttribute('aria-hidden', 'true');
      return;
    }

    await this.expectPartText(this.root, text);
    expect((await this.root.findElement()).getAttribute('aria-hidden')).not.toBe('true');
    await expect.element(this.part('badge-count')).not.toBeInTheDocument();
    await expect.element(this.part('badge-label')).not.toBeInTheDocument();
  }
}
