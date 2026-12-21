import { expect } from 'vitest';
import { page, userEvent, type Locator } from 'vitest/browser';

import { ComponentObject, type Container } from '../../test/component-object';
import { ButtonObject } from '../Button/Button.po';

export interface DialogFindOptions {
  testId?: string;
  title: string;
  description?: string;
  role?: 'dialog' | 'alertdialog';
}

export class DialogObject extends ComponentObject {
  private readonly title: string;
  private readonly description: string | undefined;
  private readonly role: 'dialog' | 'alertdialog';
  private readonly overlay: Locator;

  constructor(
    root: Locator,
    options: Omit<DialogFindOptions, 'testId'>,
    overlay: Locator = page.getByTestId('dialog-overlay'),
  ) {
    super(root);
    this.title = options.title;
    this.description = options.description;
    this.role = options.role ?? 'dialog';
    this.overlay = overlay;
  }

  static find(
    container: Container = page,
    { testId = 'dialog', title, description, role = 'dialog' }: DialogFindOptions,
  ) {
    const options = description !== undefined ? { title, description, role } : { title, role };
    return new DialogObject(
      container.getByTestId(testId),
      options,
      container.getByTestId('dialog-overlay'),
    );
  }

  private get titlePart(): Locator {
    return this.part('dialog-title');
  }

  private get descriptionPart(): Locator {
    return this.part('dialog-description');
  }

  action(testId: string, name: string): ButtonObject {
    return ButtonObject.find(this.root, { testId, name });
  }

  async pressEscape(): Promise<void> {
    await userEvent.keyboard('{Escape}');
  }

  async pressOutside(): Promise<void> {
    await this.overlay.click({ position: { x: 4, y: 4 } });
  }

  async expectOpen(): Promise<void> {
    await expect.element(this.root).toBeInTheDocument();
    await expect.element(this.root).toBeVisible();
    await this.expectAccessible();
  }

  async expectClosed(): Promise<void> {
    await expect.element(this.root).not.toBeInTheDocument();
  }

  async expectFocused(): Promise<void> {
    await expect.element(this.root).toHaveFocus();
  }

  async expectAccessible(): Promise<void> {
    await expect.element(this.root).toHaveRole(this.role);
    await expect.element(this.root).toHaveAccessibleName(this.title);
    await expect.element(this.root).toHaveAccessibleDescription(this.description ?? '');
    // eslint-disable-next-line no-restricted-syntax -- toHaveRole cannot assert heading level; getByRole verifies level 2 via the accessibility tree.
    const heading = this.root.getByRole('heading', { level: 2, name: this.title });
    await expect.element(heading).toBeVisible();
    if (this.description !== undefined) {
      await expect.element(this.descriptionPart).toBeVisible();
    } else {
      await expect.element(this.descriptionPart).not.toBeInTheDocument();
    }
  }

  async scrollToTop(): Promise<void> {
    const overlayElement = await this.overlay.findElement();
    overlayElement.scrollTop = 0;
  }

  async expectTitleReachable(): Promise<void> {
    await expect.element(this.titlePart).toBeInViewport();
    await expect.element(this.titlePart).toBeVisible();
  }

  async expectNoHorizontalOverflow(): Promise<void> {
    const overlayElement = await this.overlay.findElement();
    expect(
      overlayElement.scrollWidth,
      `dialog overlay horizontal overflow: scrollWidth (${String(overlayElement.scrollWidth)}) > clientWidth (${String(overlayElement.clientWidth)})`,
    ).toBeLessThanOrEqual(overlayElement.clientWidth);
  }
}
