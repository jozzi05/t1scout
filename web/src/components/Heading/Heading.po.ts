import { page, type Locator } from 'vitest/browser';

import { ComponentObject, type Container } from '../../test/component-object';
import type { HeadingLevel } from './Heading';

export interface HeadingFindOptions {
  testId?: string;
  name: string;
  level: HeadingLevel;
}

export class HeadingObject extends ComponentObject {
  constructor(
    root: Locator,
    private readonly scope: Container,
    private readonly testId: string,
    private readonly name: string,
    private readonly level: HeadingLevel,
  ) {
    super(root);
  }

  static find(
    container: Container = page,
    { testId = 'heading', name, level }: HeadingFindOptions,
  ) {
    return new HeadingObject(container.getByTestId(testId), container, testId, name, level);
  }

  async expectAccessible(): Promise<void> {
    await this.expectPart(this.root, 'heading', this.name);
    await this.expectPartHeading(this.scope as Locator, this.level, this.name, this.testId);
  }
}
