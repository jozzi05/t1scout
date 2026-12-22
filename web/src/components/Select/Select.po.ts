import { expect } from 'vitest';
import { page, userEvent, type Locator } from 'vitest/browser';

import type { Container } from '../../test/component-object';
import { FieldPartsObject, type FieldObjectOptions } from '../Field/Field.po';

export interface SelectFindOptions extends FieldObjectOptions {
  testId?: string;
}

export interface SelectAccessibleOptions {
  name?: string;
  expanded?: boolean;
  description?: string;
  disabled?: boolean;
}

export interface SelectOptionAccessibleOptions {
  name?: string;
  selected?: boolean;
  disabled?: boolean;
}

/**
 * Component object for `Select`. The popover and listbox render in a portal outside the root,
 * so `listbox` and `option(id)` are looked up at `page` level using ids derived from `testId`.
 */
export class SelectObject extends FieldPartsObject {
  private readonly testId: string;

  constructor(root: Locator, options: FieldObjectOptions & { testId: string }) {
    super(root, options);
    this.testId = options.testId;
  }

  static find(container: Container = page, { testId = 'select', label }: SelectFindOptions) {
    return new SelectObject(container.getByTestId(testId), { testId, label });
  }

  private get trigger(): Locator {
    return this.part(`${this.testId}-trigger`);
  }

  private get listbox(): Locator {
    return page.getByTestId(`${this.testId}-listbox`);
  }

  private option(id: string): Locator {
    return page.getByTestId(`${this.testId}-option-${id}`);
  }

  async open(): Promise<void> {
    await this.trigger.click();
  }

  async choose(id: string): Promise<void> {
    await this.option(id).click();
  }

  /**
   * Forces a click on the trigger past actionability checks so specs can prove a disabled Select
   * does not open or call `onChange`.
   */
  async pressIgnoringState(): Promise<void> {
    await this.trigger.click({ force: true });
  }

  /**
   * Forces a click on an option past actionability checks so specs can prove a disabled option
   * cannot be selected and does not call `onChange`.
   */
  async pressOptionIgnoringState(id: string): Promise<void> {
    await this.option(id).click({ force: true });
  }

  async focusWithKeyboard(): Promise<void> {
    await userEvent.tab();
    await this.expectFocused();
  }

  /** Sends a key press to the currently focused trigger or listbox without clicking first. */
  async pressKey(key: string): Promise<void> {
    await userEvent.keyboard(key);
  }

  async expectAccessible(options?: SelectAccessibleOptions): Promise<void> {
    await expect.element(this.trigger).toHaveRole('button');
    await expect.element(this.trigger).toHaveAttribute('aria-haspopup', 'listbox');
    await expect
      .element(this.trigger)
      .toHaveAttribute('aria-expanded', options?.expanded ? 'true' : 'false');
    if (options?.name !== undefined) {
      await expect.element(this.trigger).toHaveAccessibleName(options.name);
    }
    if (options?.description !== undefined) {
      await expect.element(this.trigger).toHaveAccessibleDescription(options.description);
    }
    if (options?.disabled === true) {
      await expect.element(this.trigger).toBeDisabled();
    } else if (options?.disabled === false) {
      await expect.element(this.trigger).toBeEnabled();
    }
  }

  async expectOpen(label?: string): Promise<void> {
    await expect.element(this.listbox).toBeVisible();
    await this.expectPart(this.listbox, 'listbox', label ?? this.label);
  }

  async expectClosed(): Promise<void> {
    await expect.element(this.listbox).not.toBeInTheDocument();
  }

  async expectOptionAccessible(id: string, options?: SelectOptionAccessibleOptions): Promise<void> {
    const opt = this.option(id);
    await this.expectPart(opt, 'option', options?.name);
    if (options?.selected === true) {
      await expect.element(opt).toHaveAttribute('aria-selected', 'true');
    } else if (options?.selected === false) {
      await expect.element(opt).toHaveAttribute('aria-selected', 'false');
    }
    if (options?.disabled === true) {
      await expect.element(opt).toHaveAttribute('aria-disabled', 'true');
    } else if (options?.disabled === false) {
      await expect.element(opt).not.toHaveAttribute('aria-disabled', 'true');
    }
  }

  async expectOptionFocused(id: string): Promise<void> {
    await expect.element(this.option(id)).toHaveFocus();
  }

  async expectDescription(text: string): Promise<void> {
    await this.expectPartDescription(this.trigger, text);
  }

  async expectError(text: string | null): Promise<void> {
    await this.expectPartError(this.trigger, text);
  }

  async expectEnabled(): Promise<void> {
    await expect.element(this.trigger).toBeEnabled();
  }

  async expectDisabled(): Promise<void> {
    await expect.element(this.trigger).toBeDisabled();
  }

  async expectFocused(): Promise<void> {
    await expect.element(this.trigger).toHaveFocus();
  }

  async expectNotFocused(): Promise<void> {
    await expect.element(this.trigger).not.toHaveFocus();
  }
}
