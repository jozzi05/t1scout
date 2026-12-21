import { expect } from 'vitest';
import { page } from 'vitest/browser';

import { ComponentObject, type Container } from '../../test/component-object';

export interface TimeAgoFindOptions {
  testId?: string;
}

export class TimeAgoObject extends ComponentObject {
  static find(container: Container = page, { testId = 'time-ago' }: TimeAgoFindOptions = {}) {
    return new TimeAgoObject(container.getByTestId(testId));
  }

  async expectAccessible(): Promise<void> {
    await expect.element(this.root).toHaveRole('time');
  }

  async expectPlaceholder(name: string): Promise<void> {
    await expect.element(this.root).toHaveRole('img');
    await expect.element(this.root).toHaveAccessibleName(name);
    await expect.element(this.root).not.toHaveAttribute('datetime');
  }

  async expectTextContent(expected: string): Promise<void> {
    await this.expectPartText(this.root, expected);
  }

  async expectDateTime(iso: string): Promise<void> {
    await expect.element(this.root).toHaveAttribute('datetime', iso);
  }
}
