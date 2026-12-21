import { expect } from 'vitest';
import { userEvent, type Locator } from 'vitest/browser';

import { ComponentObject } from '../../test/component-object';

export interface FieldObjectOptions {
  label: string;
}

/**
 * Shared component object base for form field catalog components (`TextField`, `NumberField`).
 * Scopes generic part lookups (`field-label`, `field-description`, `field-error`) to the root.
 */
export abstract class FieldObject extends ComponentObject {
  protected readonly label: string;

  constructor(root: Locator, options: FieldObjectOptions) {
    super(root);
    this.label = options.label;
  }

  protected abstract get input(): Locator;

  protected get labelPart(): Locator {
    return this.part('field-label');
  }

  protected get descriptionPart(): Locator {
    return this.part('field-description');
  }

  protected get errorPart(): Locator {
    return this.part('field-error');
  }

  async fill(value: string): Promise<void> {
    await this.input.fill(value);
  }

  async type(text: string): Promise<void> {
    await this.input.click();
    await userEvent.keyboard(text);
  }

  /**
   * Pastes `text` like a user, with the browser's own paste shortcut (`userEvent.paste()`, which pastes
   * the clipboard and takes no text). The input keeps its current selection, so a pasted value replaces
   * selected text. The browser has one clipboard shared by parallel spec files: the write sits right
   * before the paste, and paste tests stay in one spec file per component.
   */
  async paste(text: string): Promise<void> {
    (await this.input.findElement()).focus();
    await navigator.clipboard.writeText(text);
    await userEvent.paste();
  }

  async selectAll(): Promise<void> {
    const el = await this.input.findElement();
    if (!(el instanceof HTMLInputElement)) {
      throw new Error(`Expected HTMLInputElement for "${this.label}"`);
    }
    el.focus();
    el.setSelectionRange(0, el.value.length);
  }

  async clear(): Promise<void> {
    await this.input.fill('');
  }

  async focus(): Promise<void> {
    await this.input.click();
  }

  async blur(): Promise<void> {
    (await this.input.findElement()).blur();
  }

  async commit(): Promise<void> {
    await this.input.click();
    await userEvent.keyboard('{Enter}');
  }

  async press(key: string): Promise<void> {
    await this.input.click();
    await userEvent.keyboard(key);
  }

  async expectValue(expected: string): Promise<void> {
    await expect.element(this.input).toHaveValue(expected);
  }

  async expectDescription(text: string): Promise<void> {
    await expect.element(this.input).toHaveAccessibleDescription(text);
    await this.expectPartText(this.descriptionPart, text);
  }

  async expectError(text: string | null): Promise<void> {
    if (text === null) {
      await expect.element(this.errorPart).not.toBeInTheDocument();
      return;
    }
    await this.expectPartText(this.errorPart, text);
    await expect.element(this.input).toHaveAccessibleDescription(text);
  }

  async expectInvalid(invalid: boolean): Promise<void> {
    if (invalid) {
      await expect.element(this.input).toBeInvalid();
      await expect.element(this.input).toHaveAttribute('aria-invalid', 'true');
    } else {
      await expect.element(this.input).toBeValid();
      await expect.element(this.input).not.toHaveAttribute('aria-invalid', 'true');
    }
  }

  async expectRequired(): Promise<void> {
    await expect.element(this.input).toBeRequired();
  }

  async expectEnabled(): Promise<void> {
    await expect.element(this.input).toBeEnabled();
  }

  async expectDisabled(): Promise<void> {
    await expect.element(this.input).toBeDisabled();
  }

  async expectReadOnly(): Promise<void> {
    await expect.element(this.input).toHaveAttribute('readonly');
  }

  async expectFocused(): Promise<void> {
    await expect.element(this.input).toHaveFocus();
  }

  async expectNotFocused(): Promise<void> {
    await expect.element(this.input).not.toHaveFocus();
  }
}
