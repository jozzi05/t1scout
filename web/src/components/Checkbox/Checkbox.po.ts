import { page, type Locator } from 'vitest/browser';

import type { Container } from '../../test/component-object';
import { ToggleObject } from '../Field/Toggle.po';

export interface CheckboxFindOptions {
  testId?: string;
}

export class CheckboxObject extends ToggleObject {
  constructor(root: Locator) {
    super(root, {
      inputTestId: 'checkbox-input',
      controlTestId: 'checkbox-control',
      role: 'checkbox',
    });
  }

  static find(container: Container = page, { testId = 'checkbox' }: CheckboxFindOptions = {}) {
    return new CheckboxObject(container.getByTestId(testId));
  }
}
