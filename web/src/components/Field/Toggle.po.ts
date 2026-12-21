import { expect } from 'vitest';
import { userEvent, type Locator } from 'vitest/browser';

import { ComponentObject } from '../../test/component-object';

export interface ToggleObjectOptions {
  inputTestId: string;
  controlTestId: string;
  role: 'checkbox' | 'switch';
}

export interface ToggleAccessibleOptions {
  name?: string;
  description?: string;
}

/**
 * Shared component object base for boolean toggle catalog components (`Checkbox`, `Switch`).
 * React Aria strips `data-*` from the visually hidden native input, so components attach the
 * input test id via `inputRef` and this object asserts role, name and state on that input.
 */
export abstract class ToggleObject extends ComponentObject {
  private readonly inputTestId: string;
  private readonly controlTestId: string;
  private readonly role: 'checkbox' | 'switch';

  constructor(root: Locator, options: ToggleObjectOptions) {
    super(root);
    this.inputTestId = options.inputTestId;
    this.controlTestId = options.controlTestId;
    this.role = options.role;
  }

  protected get input(): Locator {
    return this.part(this.inputTestId);
  }

  protected get control(): Locator {
    return this.part(this.controlTestId);
  }

  protected get descriptionPart(): Locator {
    return this.part('field-description');
  }

  protected get errorPart(): Locator {
    return this.part('field-error');
  }

  async toggle(): Promise<void> {
    await this.control.click();
  }

  /**
   * Forces a click past Playwright's actionability check so specs can prove that
   * disabled toggles do not change state or call `onChange`.
   */
  async pressIgnoringState(): Promise<void> {
    await this.control.click({ force: true });
  }

  async focusWithKeyboard(): Promise<void> {
    await userEvent.tab();
    await this.expectFocused();
  }

  /** Sends a key press to the already focused input without clicking it first. */
  async pressKey(key: string): Promise<void> {
    await userEvent.keyboard(key);
  }

  async expectAccessible(options?: ToggleAccessibleOptions): Promise<void> {
    await expect.element(this.input).toHaveRole(this.role);
    if (options?.name !== undefined) {
      await expect.element(this.input).toHaveAccessibleName(options.name);
    }
    if (options?.description !== undefined) {
      await expect.element(this.input).toHaveAccessibleDescription(options.description);
    }
  }

  async expectSelected(selected: boolean): Promise<void> {
    if (selected) {
      await expect.element(this.input).toBeChecked();
    } else {
      await expect.element(this.input).not.toBeChecked();
    }
  }

  async expectEnabled(): Promise<void> {
    await expect.element(this.input).toBeEnabled();
  }

  async expectDisabled(): Promise<void> {
    await expect.element(this.input).toBeDisabled();
  }

  async expectInvalid(invalid: boolean): Promise<void> {
    if (invalid) {
      await expect.element(this.input).toBeInvalid();
    } else {
      await expect.element(this.input).toBeValid();
    }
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

  async expectFocused(): Promise<void> {
    await expect.element(this.input).toHaveFocus();
  }

  async expectNotFocused(): Promise<void> {
    await expect.element(this.input).not.toHaveFocus();
  }
}
