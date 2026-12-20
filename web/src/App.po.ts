import { page } from 'vitest/browser';

import { ComponentObject } from './test/component-object';
import { en } from './test/render';

/** Page object for the placeholder `App` screen. */
export class AppPage extends ComponentObject {
  /** Locates the rendered `App` root in the current page. */
  static find(): AppPage {
    return new AppPage(page.getByTestId('app'));
  }

  override async expectAccessible(): Promise<void> {
    await this.expectPart(this.root, 'main');
    // Level 1 is enforced by axe's page-has-heading-one rule.
    await this.expectPart(this.part('app-heading'), 'heading', en('app.name'));
    await this.expectPart(this.part('app-tagline'), 'paragraph');
  }

  /** Returns the rendered tagline text. */
  async tagline(): Promise<string> {
    const element = await this.part('app-tagline').findElement();
    return element.textContent;
  }

  /** Returns the active `<html lang>` value. */
  documentLanguage(): string {
    return document.documentElement.lang;
  }
}
