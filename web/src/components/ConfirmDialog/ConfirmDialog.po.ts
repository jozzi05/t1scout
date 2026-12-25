import { page, type Locator } from 'vitest/browser';

import type { Container } from '../../test/component-object';
import { en } from '../../test/render';
import { ButtonObject } from '../Button/Button.po';
import { DialogObject } from '../Dialog/Dialog.po';

export interface ConfirmDialogFindOptions {
  testId?: string;
  title: string;
  message: string;
  confirmLabel: string;
  cancelLabel?: string;
}

export class ConfirmDialogObject extends DialogObject {
  readonly confirmButton: ButtonObject;
  readonly cancelButton: ButtonObject;

  constructor(
    root: Locator,
    options: Omit<ConfirmDialogFindOptions, 'testId'>,
    overlay: Locator = page.getByTestId('dialog-overlay'),
  ) {
    super(
      root,
      { title: options.title, description: options.message, role: 'alertdialog' },
      overlay,
    );
    this.confirmButton = ButtonObject.find(this.root, {
      testId: 'confirm-dialog-confirm',
      name: options.confirmLabel,
    });
    this.cancelButton = ButtonObject.find(this.root, {
      testId: 'confirm-dialog-cancel',
      name: options.cancelLabel ?? en('common.action.cancel'),
    });
  }

  static override find(
    container: Container = page,
    {
      testId = 'confirm-dialog',
      title,
      message,
      confirmLabel,
      cancelLabel = en('common.action.cancel'),
    }: ConfirmDialogFindOptions,
  ) {
    return new ConfirmDialogObject(
      container.getByTestId(testId),
      { title, message, confirmLabel, cancelLabel },
      container.getByTestId('dialog-overlay'),
    );
  }

  async confirm(): Promise<void> {
    await this.confirmButton.press();
  }

  async cancel(): Promise<void> {
    await this.cancelButton.press();
  }

  override async expectAccessible(): Promise<void> {
    await super.expectAccessible();
    await this.cancelButton.expectAccessible();
    await this.confirmButton.expectAccessible();
  }
}
