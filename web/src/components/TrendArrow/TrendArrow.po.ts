import { expect } from 'vitest';
import { page, type Locator } from 'vitest/browser';

import { ComponentObject, type Container } from '../../test/component-object';

export interface TrendArrowFindOptions {
  testId?: string;
  name: string;
}

export class TrendArrowObject extends ComponentObject {
  constructor(
    root: Locator,
    private readonly name: string,
  ) {
    super(root);
  }

  static find(
    container: Container = page,
    { testId = 'trend-arrow', name }: TrendArrowFindOptions,
  ) {
    return new TrendArrowObject(container.getByTestId(testId), name);
  }

  async expectAccessible(): Promise<void> {
    await expect.element(this.root).toHaveRole('img');
    await expect.element(this.root).toHaveAccessibleName(this.name);
  }
}
