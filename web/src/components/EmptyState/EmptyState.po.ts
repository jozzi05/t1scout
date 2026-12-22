import { expect } from 'vitest';
import { page, type Locator } from 'vitest/browser';

import { ComponentObject, type Container } from '../../test/component-object';
import { ButtonObject } from '../Button/Button.po';
import { CardObject } from '../Card/Card.po';

export interface EmptyStateFindOptions {
  testId?: string;
}

export class EmptyStateObject extends ComponentObject {
  constructor(
    root: Locator,
    private readonly card: CardObject = new CardObject(root, undefined, 2, false),
  ) {
    super(root);
  }

  static find(container: Container = page, { testId = 'empty-state' }: EmptyStateFindOptions = {}) {
    return new EmptyStateObject(
      container.getByTestId(testId),
      CardObject.find(container, { testId }),
    );
  }

  private title(): Locator {
    return this.part('empty-state-title');
  }

  private body(): Locator {
    return this.part('empty-state-body');
  }

  private action(): Locator {
    return this.part('empty-state-action');
  }

  actionButton(name: string, testId = 'button'): ButtonObject {
    return ButtonObject.find(this.action(), { testId, name });
  }

  async expectAccessible(): Promise<void> {
    await expect.element(this.root).toBeInTheDocument();
    await this.card.expectAccessible();
    await this.expectPart(this.title(), 'paragraph');
    await this.expectNoHeading();
  }

  async expectTitle(title: string): Promise<void> {
    await this.expectPart(this.title(), 'paragraph');
    await this.expectPartText(this.title(), title);
  }

  async expectTitleInViewport(): Promise<void> {
    await expect.element(this.title()).toBeInViewport({ ratio: 1 });
  }

  async expectBody(text: string): Promise<void> {
    await this.expectPartText(this.body(), text);
  }

  async expectNoBody(): Promise<void> {
    await expect.element(this.body()).not.toBeInTheDocument();
  }

  async expectNoAction(): Promise<void> {
    await expect.element(this.action()).not.toBeInTheDocument();
  }

  async expectNoHeading(): Promise<void> {
    await expect.element(this.root).not.toHaveRole('heading');
    await expect.element(this.title()).not.toHaveRole('heading');
    await expect.element(this.title()).toHaveRole('paragraph');
  }
}
