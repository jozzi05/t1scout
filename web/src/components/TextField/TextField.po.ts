import { expect } from 'vitest';
import { page, type Locator } from 'vitest/browser';

import type { Container } from '../../test/component-object';
import { FieldObject, type FieldObjectOptions } from '../Field/Field.po';

export interface TextFieldFindOptions extends FieldObjectOptions {
  testId?: string;
  isPassword?: boolean;
}

export class TextFieldObject extends FieldObject {
  private readonly isPassword: boolean;

  constructor(root: Locator, options: FieldObjectOptions & { isPassword?: boolean }) {
    super(root, options);
    this.isPassword = options.isPassword ?? false;
  }

  static find(
    container: Container = page,
    { testId = 'text-field', label, isPassword }: TextFieldFindOptions,
  ) {
    return new TextFieldObject(container.getByTestId(testId), {
      label,
      ...(isPassword !== undefined ? { isPassword } : {}),
    });
  }

  protected get input(): Locator {
    return this.part('text-field-input');
  }

  async expectAccessible(): Promise<void> {
    if (this.isPassword) {
      await expect.element(this.input).toHaveAttribute('type', 'password');
    } else {
      await expect.element(this.input).toHaveRole('textbox');
    }
    await expect.element(this.input).toHaveAccessibleName(this.label);
  }
}
