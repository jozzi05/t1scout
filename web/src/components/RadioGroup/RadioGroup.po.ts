import { expect } from 'vitest';
import { page, userEvent, type Locator } from 'vitest/browser';

import type { Container } from '../../test/component-object';
import { FieldPartsObject, type FieldObjectOptions } from '../Field/Field.po';

export interface RadioGroupFindOptions extends FieldObjectOptions {
  testId?: string;
}

export interface RadioGroupAccessibleOptions {
  name?: string;
  orientation?: 'vertical' | 'horizontal';
  required?: boolean;
  invalid?: boolean;
  description?: string;
  disabled?: boolean;
}

export interface RadioOptionAccessibleOptions {
  name?: string;
  checked?: boolean;
  disabled?: boolean;
  description?: string;
}

/**
 * Component object for `RadioGroup`. React Aria strips `data-*` from the hidden native radio
 * inputs, so `RadioGroup` attaches `${testId}-option-<id>-input` via `inputRef`.
 */
export class RadioGroupObject extends FieldPartsObject {
  private readonly testId: string;

  constructor(root: Locator, options: FieldObjectOptions & { testId: string }) {
    super(root, options);
    this.testId = options.testId;
  }

  static find(
    container: Container = page,
    { testId = 'radio-group', label }: RadioGroupFindOptions,
  ) {
    return new RadioGroupObject(container.getByTestId(testId), { testId, label });
  }

  private optionRoot(id: string): Locator {
    return this.part(`${this.testId}-option-${id}`);
  }

  private optionInput(id: string): Locator {
    return this.optionRoot(id).getByTestId(`${this.testId}-option-${id}-input`);
  }

  private optionControl(id: string): Locator {
    return this.optionRoot(id).getByTestId(`${this.testId}-option-${id}-control`);
  }

  private optionDescriptionPart(id: string): Locator {
    return this.optionRoot(id).getByTestId(`${this.testId}-option-${id}-description`);
  }

  async choose(id: string): Promise<void> {
    await this.optionControl(id).click();
  }

  /**
   * Forces a click past Playwright's actionability check so specs can prove disabled groups or
   * options do not change selection or call `onChange`.
   */
  async pressIgnoringState(id: string): Promise<void> {
    await this.optionControl(id).click({ force: true });
  }

  async focusWithKeyboard(): Promise<void> {
    await userEvent.tab();
  }

  /** Sends a key press to the currently focused radio without clicking it first. */
  async pressKey(key: string): Promise<void> {
    await userEvent.keyboard(key);
  }

  async expectAccessible(options?: RadioGroupAccessibleOptions): Promise<void> {
    await this.expectPart(this.root, 'radiogroup', options?.name ?? this.label);
    await expect
      .element(this.root)
      .toHaveAttribute('aria-orientation', options?.orientation ?? 'vertical');
    if (options?.required === true) {
      await expect.element(this.root).toHaveAttribute('aria-required', 'true');
    } else if (options?.required === false) {
      await expect.element(this.root).not.toHaveAttribute('aria-required', 'true');
    }
    if (options?.invalid === true) {
      await expect.element(this.root).toHaveAttribute('aria-invalid', 'true');
    } else if (options?.invalid === false) {
      await expect.element(this.root).not.toHaveAttribute('aria-invalid', 'true');
    }
    if (options?.disabled === true) {
      await expect.element(this.root).toHaveAttribute('aria-disabled', 'true');
    } else if (options?.disabled === false) {
      await expect.element(this.root).not.toHaveAttribute('aria-disabled', 'true');
    }
    if (options?.description !== undefined) {
      await expect.element(this.root).toHaveAccessibleDescription(options.description);
    }
  }

  async expectOptionAccessible(id: string, options?: RadioOptionAccessibleOptions): Promise<void> {
    const input = this.optionInput(id);
    await this.expectPart(input, 'radio', options?.name);
    if (options?.checked === true) {
      await expect.element(input).toBeChecked();
    } else if (options?.checked === false) {
      await expect.element(input).not.toBeChecked();
    }
    if (options?.disabled === true) {
      await expect.element(input).toBeDisabled();
    } else if (options?.disabled === false) {
      await expect.element(input).toBeEnabled();
    }
    if (options?.description !== undefined) {
      await expect.element(input).toHaveAccessibleDescription(options.description);
    }
  }

  async expectOptionChecked(id: string, checked: boolean): Promise<void> {
    if (checked) {
      await expect.element(this.optionInput(id)).toBeChecked();
    } else {
      await expect.element(this.optionInput(id)).not.toBeChecked();
    }
  }

  async expectOptionDisabled(id: string, disabled: boolean): Promise<void> {
    if (disabled) {
      await expect.element(this.optionInput(id)).toBeDisabled();
    } else {
      await expect.element(this.optionInput(id)).toBeEnabled();
    }
  }

  async expectOptionFocused(id: string): Promise<void> {
    await expect.element(this.optionInput(id)).toHaveFocus();
  }

  async expectOptionNotFocused(id: string): Promise<void> {
    await expect.element(this.optionInput(id)).not.toHaveFocus();
  }

  async expectOptionDescriptionText(id: string, text: string): Promise<void> {
    await this.expectPartText(this.optionDescriptionPart(id), text);
  }

  async expectDescription(text: string): Promise<void> {
    await this.expectPartDescription(this.root, text);
  }

  async expectError(text: string | null): Promise<void> {
    await this.expectPartError(this.root, text);
  }
}
