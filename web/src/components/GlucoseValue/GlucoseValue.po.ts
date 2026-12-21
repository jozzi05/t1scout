import { expect } from 'vitest';
import { page, type Locator } from 'vitest/browser';

import { ComponentObject, type Container } from '../../test/component-object';

export interface GlucoseValueFindOptions {
  testId?: string;
  name: string;
}

export class GlucoseValueObject extends ComponentObject {
  constructor(
    root: Locator,
    private readonly name: string,
  ) {
    super(root);
  }

  static find(
    container: Container = page,
    { testId = 'glucose-value', name }: GlucoseValueFindOptions,
  ) {
    return new GlucoseValueObject(container.getByTestId(testId), name);
  }

  async expectAccessible(): Promise<void> {
    await expect.element(this.root).toHaveRole('img');
    await expect.element(this.root).toHaveAccessibleName(this.name);
  }

  async expectName(expected: string): Promise<void> {
    await expect.element(this.root).toHaveAccessibleName(expected);
  }
}
