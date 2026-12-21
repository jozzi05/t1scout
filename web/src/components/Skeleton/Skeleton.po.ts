import { expect } from 'vitest';
import { page, type Locator } from 'vitest/browser';

import { expectHiddenFromAssistiveTech } from '../../test/axe';
import { ComponentObject, type Container } from '../../test/component-object';
import { en } from '../../test/render';

export interface SkeletonFindOptions {
  testId?: string;
}

export class SkeletonObject extends ComponentObject {
  static find(container: Container = page, { testId = 'skeleton' }: SkeletonFindOptions = {}) {
    return new SkeletonObject(container.getByTestId(testId));
  }

  private lines(): Locator {
    return this.part('skeleton-line');
  }

  private block(): Locator {
    return this.part('skeleton-block');
  }

  private loadingText(): Locator {
    return this.part('skeleton-loading');
  }

  async expectAccessible(): Promise<void> {
    const loading = en('skeleton.loading');
    await expect.element(this.root).toHaveRole('status');
    await expect.element(this.root).toHaveTextContent(loading);
    await this.expectPartText(this.loadingText(), loading);
    await this.expectBarsHidden();
  }

  async expectBarsHidden(): Promise<void> {
    const bars = [...this.lines().all(), ...this.block().all()];
    expect(bars.length).toBeGreaterThan(0);
    for (const bar of bars) {
      await expectHiddenFromAssistiveTech(bar);
    }
  }

  async expectLineCount(expected: number): Promise<void> {
    await expect.poll(() => this.lines().elements().length).toBe(expected);
    await expect.element(this.block()).not.toBeInTheDocument();
  }

  async expectBlock(): Promise<void> {
    await expect.poll(() => this.block().elements().length).toBe(1);
    await expect.poll(() => this.lines().elements().length).toBe(0);
  }

  async expectSingleStatus(): Promise<void> {
    await expect.poll(() => this.root.elements().length).toBe(1);
    await expect.poll(() => this.loadingText().elements().length).toBe(1);
    await this.expectAccessible();
  }
}
