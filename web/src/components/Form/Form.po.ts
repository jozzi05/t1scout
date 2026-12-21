import { expect } from 'vitest';
import { page, type Locator } from 'vitest/browser';

import { ComponentObject, type Container } from '../../test/component-object';
import { ButtonObject, type ButtonFindOptions } from '../Button/Button.po';
import { TextFieldObject, type TextFieldFindOptions } from '../TextField/TextField.po';

export interface FormFindOptions {
  testId?: string;
  name?: string;
  submitLabel?: string;
}

export interface SubmitProbe {
  readonly count: number;
  readonly defaultPrevented: boolean[];
  dispose: () => void;
}

/**
 * Attaches a bubble-phase `submit` listener on `window` to verify that default form
 * navigation is prevented. Call `dispose()` (or pass it to `onTestFinished`) after use.
 */
export function observeFormSubmits(): SubmitProbe {
  const defaultPrevented: boolean[] = [];
  const listener = (event: SubmitEvent) => {
    defaultPrevented.push(event.defaultPrevented);
  };
  window.addEventListener('submit', listener);
  return {
    get count() {
      return defaultPrevented.length;
    },
    defaultPrevented,
    dispose() {
      window.removeEventListener('submit', listener);
    },
  };
}

export class FormObject extends ComponentObject {
  private readonly name: string | undefined;
  private readonly submitLabel: string | undefined;

  constructor(root: Locator, options: Omit<FormFindOptions, 'testId'> = {}) {
    super(root);
    this.name = options.name;
    this.submitLabel = options.submitLabel;
  }

  static find(
    container: Container = page,
    { testId = 'form', name, submitLabel }: FormFindOptions = {},
  ) {
    return new FormObject(container.getByTestId(testId), {
      ...(name !== undefined ? { name } : {}),
      ...(submitLabel !== undefined ? { submitLabel } : {}),
    });
  }

  field(options: TextFieldFindOptions): TextFieldObject {
    return TextFieldObject.find(this.root, options);
  }

  submitButton(options: ButtonFindOptions): ButtonObject {
    return ButtonObject.find(this.root, options);
  }

  async expectAccessible(): Promise<void> {
    if (this.name !== undefined) {
      await expect.element(this.root).toHaveRole('form');
      await expect.element(this.root).toHaveAccessibleName(this.name);
      return;
    }

    await expect.element(this.root).toBeInTheDocument();
    if (this.submitLabel !== undefined) {
      await this.submitButton({ name: this.submitLabel }).expectAccessible();
    }
  }
}
