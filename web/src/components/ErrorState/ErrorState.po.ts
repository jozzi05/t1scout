import { expect } from 'vitest';
import { page } from 'vitest/browser';

import { ComponentObject, type Container } from '../../test/component-object';
import { en } from '../../test/render';
import { ButtonObject } from '../Button/Button.po';
import { EmptyStateObject } from '../EmptyState/EmptyState.po';

export interface ErrorStateFindOptions {
  testId?: string;
}

export class ErrorStateObject extends ComponentObject {
  private readonly empty = new EmptyStateObject(this.root);
  readonly retryButton = ButtonObject.find(this.root, {
    testId: 'error-state-retry',
    name: en('common.action.retry'),
  });

  static find(container: Container = page, { testId = 'error-state' }: ErrorStateFindOptions = {}) {
    return new ErrorStateObject(container.getByTestId(testId));
  }

  async retry(): Promise<void> {
    await this.retryButton.press();
  }

  async expectAccessible(): Promise<void> {
    await this.empty.expectAccessible();
  }

  async expectTitle(title: string): Promise<void> {
    await this.empty.expectTitle(title);
  }

  async expectBody(text: string): Promise<void> {
    await this.empty.expectBody(text);
  }

  async expectRetry(): Promise<void> {
    await this.retryButton.expectAccessible();
    await this.retryButton.expectName(en('common.action.retry'));
  }

  async expectNoRetry(): Promise<void> {
    await expect.element(this.part('error-state-retry')).not.toBeInTheDocument();
    await this.empty.expectNoAction();
  }

  async expectRetrying(retrying: boolean): Promise<void> {
    await this.expectRetry();
    if (retrying) {
      await this.retryButton.expectPending();
    } else {
      await this.retryButton.expectNotPending();
    }
  }
}
