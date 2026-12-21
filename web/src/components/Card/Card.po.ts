import { expect } from 'vitest';
import { page, type Locator } from 'vitest/browser';

import { ComponentObject, type Container } from '../../test/component-object';
import type { CardHeadingLevel } from './Card';

export interface CardFindOptions {
  testId?: string;
  heading?: string;
  headingLevel?: CardHeadingLevel;
  landmark?: boolean;
}

export class CardObject extends ComponentObject {
  constructor(
    root: Locator,
    private readonly heading: string | undefined,
    private readonly headingLevel: CardHeadingLevel,
    private readonly landmark: boolean,
  ) {
    super(root);
  }

  static find(
    container: Container = page,
    { testId = 'card', heading, headingLevel = 2, landmark = false }: CardFindOptions = {},
  ) {
    return new CardObject(container.getByTestId(testId), heading, headingLevel, landmark);
  }

  actions(): Locator {
    return this.part('card-actions');
  }

  async expectAccessible(): Promise<void> {
    if (this.landmark) {
      if (this.heading === undefined) {
        throw new Error('A landmark card needs a heading name');
      }
      await this.expectPart(this.root, 'region', this.heading);
    } else {
      await expect.element(this.root).not.toHaveRole('region');
    }

    if (this.heading !== undefined) {
      await this.expectHeading(this.headingLevel, this.heading);
    } else {
      await expect.element(this.part('card-heading')).not.toBeInTheDocument();
    }
  }

  async expectHeading(level: CardHeadingLevel, name: string): Promise<void> {
    const heading = this.part('card-heading');
    await this.expectPart(heading, 'heading', name);
    expect((await heading.findElement()).tagName).toBe(`H${String(level)}`);
  }

  async expectBody(text: string): Promise<void> {
    await this.expectPartText(this.part('card-body'), text);
  }
}
