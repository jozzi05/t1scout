import { expect } from 'vitest';
import { page, userEvent } from 'vitest/browser';

import { ComponentObject, type Container } from '../../test/component-object';
import { en } from '../../test/render';
import { ButtonObject } from '../Button/Button.po';
import type { AlertTone } from './Alert';

export interface AlertFindOptions {
  testId?: string;
}

const toneWords: Record<AlertTone, string> = {
  info: en('common.tone.info'),
  warning: en('common.tone.warning'),
  critical: en('common.tone.critical'),
};

export class AlertObject extends ComponentObject {
  static find(container: Container = page, { testId = 'alert' }: AlertFindOptions = {}) {
    return new AlertObject(container.getByTestId(testId));
  }

  private get dismissButton(): ButtonObject {
    return ButtonObject.find(this.root, { testId: 'alert-dismiss', name: en('alert.dismiss') });
  }

  action(testId: string, name: string): ButtonObject {
    return ButtonObject.find(this.root, { testId, name });
  }

  async expectAccessible(): Promise<void> {
    await expect.element(this.root).toBeInTheDocument();
    await expect.element(this.part('alert-tone')).toHaveAttribute('aria-hidden', 'true');
    await expect.element(this.part('alert-content')).not.toHaveAttribute('aria-hidden');
    await expect.element(this.part('alert-title')).toBeInTheDocument();
  }

  async expectAbsent(): Promise<void> {
    await expect.element(this.root).not.toBeInTheDocument();
  }

  async expectTone(tone: AlertTone): Promise<void> {
    await expect.element(this.part('alert-tone')).toHaveAttribute('aria-hidden', 'true');
    await expect.element(this.part('alert-tone-word')).toHaveTextContent(toneWords[tone]);
  }

  async expectRole(role: 'alert' | 'status' | null): Promise<void> {
    if (role === null) {
      await expect.element(this.root).not.toHaveAttribute('role');
      return;
    }
    await expect.element(this.root).toHaveRole(role);
  }

  async expectTitle(tone: AlertTone, title: string): Promise<void> {
    await expect.element(this.part('alert-title')).toHaveTextContent(`${toneWords[tone]} ${title}`);
  }

  async expectBody(body: string): Promise<void> {
    await this.expectPartText(this.part('alert-body'), body);
  }

  async expectDismissVisible(): Promise<void> {
    await this.dismissButton.expectAccessible();
  }

  async expectNoDismiss(): Promise<void> {
    await expect.element(this.part('alert-dismiss')).not.toBeInTheDocument();
  }

  async expectDismissFocused(): Promise<void> {
    await this.dismissButton.expectFocused();
  }

  async focusDismiss(): Promise<void> {
    const element = await this.part('alert-dismiss').findElement();
    if (element instanceof HTMLElement) {
      element.focus();
    }
    await this.dismissButton.expectFocused();
  }

  async dismiss(): Promise<void> {
    await this.dismissButton.press();
  }

  async pressDismissKey(key: 'Enter' | 'Space'): Promise<void> {
    await this.focusDismiss();
    await userEvent.keyboard(key === 'Space' ? ' ' : '{Enter}');
  }
}
