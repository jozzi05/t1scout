import { expect } from 'vitest';
import { page } from 'vitest/browser';

import { ComponentObject, type Container } from '../../test/component-object';
import { en } from '../../test/render';
import type { PillTone } from './Pill';

export interface PillFindOptions {
  testId?: string;
}

const toneWords: Record<Exclude<PillTone, 'neutral'>, string> = {
  success: en('common.tone.success'),
  warning: en('common.tone.warning'),
  danger: en('pill.tone.danger'),
};

export class PillObject extends ComponentObject {
  static find(container: Container = page, { testId = 'pill' }: PillFindOptions = {}) {
    return new PillObject(container.getByTestId(testId));
  }

  async expectAccessible(): Promise<void> {
    await expect.element(this.root).toBeInTheDocument();
    await expect.element(this.part('pill-value')).toBeInTheDocument();
  }

  async expectTone(tone: PillTone): Promise<void> {
    const rootText = (await this.root.findElement()).textContent;

    if (tone === 'neutral') {
      await expect.element(this.part('pill-tone')).not.toBeInTheDocument();
      for (const word of Object.values(toneWords)) {
        expect(rootText.includes(word)).toBe(false);
      }
      return;
    }

    const toneWord = toneWords[tone];
    await expect.element(this.part('pill-tone')).toHaveAttribute('aria-hidden', 'true');
    expect(rootText.startsWith(toneWord)).toBe(true);
  }

  async expectText(label: string | undefined, value: string): Promise<void> {
    if (label === undefined) {
      await expect.element(this.part('pill-label')).not.toBeInTheDocument();
    } else {
      await this.expectPartText(this.part('pill-label'), label);
    }
    await this.expectPartText(this.part('pill-value'), value);
  }

  async expectIcon(): Promise<void> {
    await expect.element(this.part('pill-icon')).toHaveAttribute('aria-hidden', 'true');
  }
}
