import { expect } from 'vitest';
import { userEvent, type Locator } from 'vitest/browser';

import { ComponentObject } from '../../test/component-object';

export interface FieldObjectOptions {
  label: string;
}

/**
 * Shared component object base for field catalog components that expose label, description and
 * error parts (`TextField`, `NumberField`, `Select`, `RadioGroup`).
 */
export abstract class FieldPartsObject extends ComponentObject {
  protected readonly label: string;

  constructor(root: Locator, options: FieldObjectOptions) {
    super(root);
    this.label = options.label;
  }

  protected get labelPart(): Locator {
    return this.part('field-label');
  }

  protected get descriptionPart(): Locator {
    return this.part('field-description');
  }

  protected get errorPart(): Locator {
    return this.part('field-error');
  }

  protected async expectPartDescription(target: Locator, text: string): Promise<void> {
    await expect.element(target).toHaveAccessibleDescription(text);
    await this.expectPartText(this.descriptionPart, text);
  }

  protected async expectPartError(target: Locator, text: string | null): Promise<void> {
    if (text === null) {
      await expect.element(this.errorPart).not.toBeInTheDocument();
      return;
    }
    await this.expectPartText(this.errorPart, text);
    await expect.element(target).toHaveAccessibleDescription(text);
  }
}

/**
 * Shared component object base for text-input form field catalog components (`TextField`,
 * `NumberField`). Extends `FieldPartsObject` with input editing and native validity assertions.
 */
export abstract class FieldObject extends FieldPartsObject {
  protected abstract get input(): Locator;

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
    await this.expectPartDescription(this.input, text);
  }

  async expectError(text: string | null): Promise<void> {
    await this.expectPartError(this.input, text);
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
