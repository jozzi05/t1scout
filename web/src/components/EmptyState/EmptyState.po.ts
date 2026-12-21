import { expect } from 'vitest';
import { page, type Locator } from 'vitest/browser';

import { ComponentObject, type Container } from '../../test/component-object';
import { ButtonObject } from '../Button/Button.po';

export interface EmptyStateFindOptions {
  testId?: string;
}

export class EmptyStateObject extends ComponentObject {
  static find(container: Container = page, { testId = 'empty-state' }: EmptyStateFindOptions = {}) {
    return new EmptyStateObject(container.getByTestId(testId));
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
    await this.expectPart(this.title(), 'paragraph');
    await this.expectNoHeading();
  }

  async expectTitle(title: string): Promise<void> {
    await this.expectPart(this.title(), 'paragraph');
    await this.expectPartText(this.title(), title);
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
    await expect.element(this.title()).not.toHaveRole('heading');
    await expect.element(this.title()).toHaveRole('paragraph');
  }
}
