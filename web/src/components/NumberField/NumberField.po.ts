import { expect } from 'vitest';
import { page, type Locator } from 'vitest/browser';

import type { Container } from '../../test/component-object';
import { FieldObject, type FieldObjectOptions } from '../Field/Field.po';

export interface NumberFieldFindOptions extends FieldObjectOptions {
  testId?: string;
  unit?: string;
}

export class NumberFieldObject extends FieldObject {
  private readonly unit: string | undefined;

  constructor(root: Locator, options: FieldObjectOptions & { unit?: string }) {
    super(root, options);
    this.unit = options.unit;
  }

  static find(
    container: Container = page,
    { testId = 'number-field', label, unit }: NumberFieldFindOptions,
  ) {
    return new NumberFieldObject(container.getByTestId(testId), {
      label,
      ...(unit !== undefined ? { unit } : {}),
    });
  }

  protected get input(): Locator {
    return this.part('number-field-input');
  }

  private get unitPart(): Locator {
    return this.part('number-field-unit');
  }

  async wheel(deltaY: number): Promise<void> {
    const el = await this.input.findElement();
    el.dispatchEvent(new WheelEvent('wheel', { deltaY, bubbles: true, cancelable: true }));
  }

  async expectAccessible(): Promise<void> {
    await expect.element(this.input).toHaveRole('textbox');
    const expectedName = this.unit ? `${this.label} ${this.unit}` : this.label;
    await expect.element(this.input).toHaveAccessibleName(expectedName);
    if (this.unit !== undefined) {
      await this.expectPartText(this.unitPart, this.unit);
    } else {
      await expect.element(this.unitPart).not.toBeInTheDocument();
    }
  }
}
