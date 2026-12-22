import { expect } from 'vitest';
import { page, type Locator } from 'vitest/browser';

import { ComponentObject, type Container } from '../../test/component-object';
import type { TextElement } from './Text';

export interface TextFindOptions {
  testId?: string;
  as?: TextElement;
}

export class TextObject extends ComponentObject {
  constructor(
    root: Locator,
    private readonly as: TextElement,
  ) {
    super(root);
  }

  static find(container: Container = page, { testId = 'text', as = 'p' }: TextFindOptions = {}) {
    return new TextObject(container.getByTestId(testId), as);
  }

  async expectAccessible(): Promise<void> {
    if (this.as === 'span') {
      await expect.element(this.root).not.toHaveRole('paragraph');
      return;
    }
    await this.expectPart(this.root, 'paragraph');
  }

  async expectText(expected: string): Promise<void> {
    await this.expectPartText(this.root, expected);
  }
}
