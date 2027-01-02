import { expect } from 'vitest';
import { page, type Locator } from 'vitest/browser';

import { AlertObject } from '../../../components/Alert/Alert.po';
import { ButtonObject } from '../../../components/Button/Button.po';
import { CardObject } from '../../../components/Card/Card.po';
import { DialogObject } from '../../../components/Dialog/Dialog.po';
import { PillObject } from '../../../components/Pill/Pill.po';
import { SelectObject } from '../../../components/Select/Select.po';
import { TextFieldObject } from '../../../components/TextField/TextField.po';
import { ToastRegionObject } from '../../../components/Toast/Toast.po';
import { ComponentObject, type Container } from '../../../test/component-object';
import { en } from '../../../test/render';

/** Page object for the theme sample (src/catalog/prototypes/ThemeSample/). */
export class ThemeSampleObject extends ComponentObject {
  static find(container: Container = page): ThemeSampleObject {
    return new ThemeSampleObject(container.getByTestId('theme-sample'));
  }

  /** The `main` landmark with the page title as its `h1`. */
  override async expectAccessible(): Promise<void> {
    await expect.element(this.root).toHaveRole('main');
    await this.expectPartHeading(
      this.root,
      1,
      en('catalog.prototype.themeSample.title'),
      'theme-sample-title',
    );
  }

  /** The parts in the chosen theme. */
  current(): ThemeSamplePartsObject {
    return new ThemeSamplePartsObject(
      this.part('theme-sample-default'),
      en('catalog.prototype.themeSample.current'),
    );
  }

  /** The same parts inside the subtree that carries `data-theme="example"`. */
  subtree(): ThemeSamplePartsObject {
    return new ThemeSamplePartsObject(
      this.part('theme-sample-subtree'),
      en('catalog.prototype.themeSample.subtree'),
    );
  }
}

/** One copy of the sample parts: a named region with a card, fields, buttons, a pill and an alert. */
export class ThemeSamplePartsObject extends ComponentObject {
  constructor(
    root: Locator,
    private readonly heading: string,
  ) {
    super(root);
  }

  private button(testId: string, name: string): ButtonObject {
    return ButtonObject.find(this.root, { testId, name });
  }

  private get dialogTrigger(): ButtonObject {
    return this.button('theme-sample-open-dialog', en('catalog.sample.dialogOpen'));
  }

  private get toastTrigger(): ButtonObject {
    return this.button('theme-sample-show-toast', en('catalog.sample.toastInfoTrigger'));
  }

  /** The region, named by its heading, and every part in it. */
  override async expectAccessible(): Promise<void> {
    await expect.element(this.root).toHaveRole('region');
    await expect.element(this.root).toHaveAccessibleName(this.heading);
    await this.expectPartHeading(this.root, 2, this.heading, 'theme-sample-heading');
    await CardObject.find(this.root, {
      heading: en('catalog.sample.cardHeading'),
      headingLevel: 3,
    }).expectAccessible();
    await TextFieldObject.find(this.root, {
      label: en('catalog.sample.textFieldLabel'),
    }).expectAccessible();
    await SelectObject.find(this.root, {
      label: en('catalog.sample.selectLabel'),
    }).expectAccessible();
    await this.button('theme-sample-save', en('common.action.save')).expectAccessible();
    await this.button('theme-sample-cancel', en('common.action.cancel')).expectAccessible();
    await PillObject.find(this.root).expectAccessible();
    const alert = AlertObject.find(this.root);
    await alert.expectAccessible();
    await alert.expectTitle('info', en('catalog.sample.alertInfoTitle'));
    await alert
      .action('theme-sample-alert-action', en('catalog.sample.alertActionLabel'))
      .expectAccessible();
    await this.dialogTrigger.expectAccessible();
    await this.toastTrigger.expectAccessible();
  }

  /** Opens the dialog and returns it (portalled, so found on the page). */
  async openDialog(): Promise<DialogObject> {
    await this.dialogTrigger.press();
    return DialogObject.find(page, { title: en('catalog.sample.dialogTitle') });
  }

  /** Shows the info toast and returns the toast region. */
  async showToast(): Promise<ToastRegionObject> {
    await this.toastTrigger.press();
    return ToastRegionObject.find();
  }
}
