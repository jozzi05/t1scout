import { page, type Locator } from 'vitest/browser';

import type { Container } from '../../test/component-object';
import { ToggleObject } from '../Field/Toggle.po';

export interface SwitchFindOptions {
  testId?: string;
}

export class SwitchObject extends ToggleObject {
  constructor(root: Locator) {
    super(root, {
      inputTestId: 'switch-input',
      controlTestId: 'switch-control',
      role: 'switch',
    });
  }

  static find(container: Container = page, { testId = 'switch' }: SwitchFindOptions = {}) {
    return new SwitchObject(container.getByTestId(testId));
  }
}
