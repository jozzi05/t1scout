import { expect } from 'vitest';
import { page, type Locator } from 'vitest/browser';

import { ComponentObject, type Container } from '../../test/component-object';
import { en } from '../../test/render';

export interface ButtonFindOptions {
  testId?: string;
  name: string;
}

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

export class ButtonObject extends ComponentObject {
  constructor(
    root: Locator,
    private readonly name: string,
  ) {
    super(root);
  }

  static find(container: Container = page, { testId = 'button', name }: ButtonFindOptions) {
    return new ButtonObject(container.getByTestId(testId), name);
  }

  private get spinner(): Locator {
    return this.part('button-spinner');
  }

  async press(): Promise<void> {
    await this.root.click();
  }

  /**
   * Forces a click past Playwright's actionability check so specs can prove that
   * disabled or pending buttons do not fire `onPress` or submit forms.
   */
  async pressIgnoringState(): Promise<void> {
    await this.root.click({ force: true });
  }

  async expectAccessible(): Promise<void> {
    await expect.element(this.root).toHaveRole('button');
    const isPending = this.root.element().hasAttribute('data-pending');
    await expect
      .element(this.root)
      .toHaveAccessibleName(isPending ? new RegExp(escapeRegExp(this.name)) : this.name);
  }

  async expectName(expected: string): Promise<void> {
    await expect.element(this.root).toHaveAccessibleName(expected);
  }

  async expectEnabled(): Promise<void> {
    await expect.element(this.root).toBeEnabled();
  }

  async expectDisabled(): Promise<void> {
    await expect.element(this.root).toBeDisabled();
  }

  async expectExpanded(expanded: boolean): Promise<void> {
    await expect.element(this.root).toHaveAttribute('aria-expanded', String(expanded));
  }

  async expectPending(): Promise<void> {
    const pendingLabel = en('button.pending');
    await expect.element(this.root).toHaveAttribute('aria-disabled', 'true');
    // The pending text is proven through the progressbar's name and the aria-labelledby link
    // (Chromium's AX tree includes it; Playwright's JS name calculation drops it).
    await this.expectPart(this.spinner, 'progressbar', pendingLabel);
    const buttonElement = this.root.element();
    if (buttonElement.getAttribute('aria-label') !== null) {
      const spinnerId = this.spinner.element().getAttribute('id') ?? '';
      const labelledBy = (buttonElement.getAttribute('aria-labelledby') ?? '').split(/\s+/);
      expect(spinnerId).not.toBe('');
      expect(labelledBy).toContain(buttonElement.getAttribute('id'));
      expect(labelledBy).toContain(spinnerId);
    }
  }

  async expectNotPending(): Promise<void> {
    await expect.element(this.root).not.toHaveAttribute('aria-disabled', 'true');
    await expect.element(this.spinner).not.toBeInTheDocument();
  }

  async expectFocused(): Promise<void> {
    await expect.element(this.root).toHaveFocus();
  }

  async expectNotFocused(): Promise<void> {
    await expect.element(this.root).not.toHaveFocus();
  }

  async expectInViewport(): Promise<void> {
    await expect.element(this.root).toBeInViewport();
  }
}
