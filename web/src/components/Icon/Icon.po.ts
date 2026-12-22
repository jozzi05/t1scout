import { expect } from 'vitest';
import { page } from 'vitest/browser';

import { ComponentObject, type Container } from '../../test/component-object';

export interface IconFindOptions {
  testId?: string;
}

export class IconObject extends ComponentObject {
  static find(container: Container = page, { testId = 'icon' }: IconFindOptions = {}) {
    return new IconObject(container.getByTestId(testId));
  }

  async expectAccessible(): Promise<void> {
    await expect.element(this.root).toBeInTheDocument();
    await expect.element(this.root).toHaveAttribute('aria-hidden', 'true');
  }
}
