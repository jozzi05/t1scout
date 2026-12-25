import { expect } from 'vitest';
import { page, userEvent } from 'vitest/browser';

import { ComponentObject, type Container } from '../../test/component-object';
import { en } from '../../test/render';
import { ButtonObject } from '../Button/Button.po';
import type { ToastTone } from './useToast';

const toneWords: Record<ToastTone, string> = {
  info: en('common.tone.info'),
  success: en('common.tone.success'),
  warning: en('common.tone.warning'),
  critical: en('common.tone.critical'),
};

export class ToastObject extends ComponentObject {
  private get dismissButton(): ButtonObject {
    return ButtonObject.find(this.root, { testId: 'toast-dismiss', name: en('toast.dismiss') });
  }

  async expectAccessible(): Promise<void> {
    await expect.element(this.root).toHaveRole('alertdialog');
    await expect.element(this.part('toast-content')).toHaveRole('alert');
    await expect.element(this.part('toast-tone')).toHaveAttribute('aria-hidden', 'true');
    await this.dismissButton.expectAccessible();
  }

  async expectTone(tone: ToastTone): Promise<void> {
    await expect.element(this.part('toast-tone')).toHaveAttribute('aria-hidden', 'true');
    await expect.element(this.part('toast-tone-word')).toHaveTextContent(toneWords[tone]);
  }

  async expectTitle(tone: ToastTone, title: string): Promise<void> {
    const expected = `${toneWords[tone]} ${title}`;
    await expect.element(this.part('toast-title')).toHaveTextContent(expected);
    await expect.element(this.root).toHaveAccessibleName(expected);
  }

  async expectDescription(description: string): Promise<void> {
    await this.expectPartText(this.part('toast-description'), description);
    await expect.element(this.root).toHaveAccessibleDescription(description);
  }

  async expectNoDescription(): Promise<void> {
    await expect.element(this.part('toast-description')).not.toBeInTheDocument();
    await expect.element(this.root).toHaveAccessibleDescription('');
  }

  async expectDismissName(): Promise<void> {
    await this.dismissButton.expectName(en('toast.dismiss'));
  }

  async expectFocused(): Promise<void> {
    await expect.element(this.root).toHaveFocus();
  }

  async expectDismissFocused(): Promise<void> {
    await this.dismissButton.expectFocused();
  }

  async focus(): Promise<void> {
    const element = await this.root.findElement();
    if (element instanceof HTMLElement) {
      element.focus();
    }
    await this.expectFocused();
  }

  async dismiss(): Promise<void> {
    await this.dismissButton.press();
  }

  async pressDismissKey(key: 'Enter' | 'Space'): Promise<void> {
    const element = await this.part('toast-dismiss').findElement();
    if (element instanceof HTMLElement) {
      element.focus();
    }
    await this.dismissButton.expectFocused();
    await userEvent.keyboard(key === 'Space' ? ' ' : '{Enter}');
  }
}

export class ToastRegionObject extends ComponentObject {
  static find(container: Container = page) {
    return new ToastRegionObject(container.getByTestId('toast-region'));
  }

  toast(index = 0): ToastObject {
    return new ToastObject(this.part('toast').nth(index));
  }

  async expectAbsent(): Promise<void> {
    await expect.element(this.root).not.toBeInTheDocument();
  }

  async expectAccessible(): Promise<void> {
    await expect.element(this.root).toHaveRole('region');
    await expect.element(this.root).toHaveAccessibleName(en('toast.region'));
  }

  async expectFocused(): Promise<void> {
    await expect.element(this.root).toHaveFocus();
  }

  async expectCount(count: number): Promise<void> {
    await expect.poll(() => this.part('toast').elements().length).toBe(count);
  }

  async expectContainsTitle(title: string): Promise<void> {
    await expect
      .poll(() => {
        const titles = this.part('toast-title').elements();
        return titles.some((el) => el.textContent.endsWith(title));
      })
      .toBe(true);
  }

  async expectMissingTitle(title: string): Promise<void> {
    await expect
      .poll(() => {
        const titles = this.part('toast-title').elements();
        return titles.some((el) => el.textContent.endsWith(title));
      })
      .toBe(false);
  }

  async dismissByTitle(title: string): Promise<void> {
    const elements = this.part('toast-title').elements();
    const index = elements.findIndex((el) => el.textContent.endsWith(title));
    expect(index, `toast with title "${title}" not found`).toBeGreaterThanOrEqual(0);
    await this.toast(index).dismiss();
  }
}
