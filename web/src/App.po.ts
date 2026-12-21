import { expect } from 'vitest';
import { page } from 'vitest/browser';

import { ComponentObject, type Container } from './test/component-object';
import { en } from './test/render';

/** Page object for the placeholder `App` screen. */
export class AppPage extends ComponentObject {
  /**
   * Locates the rendered `App` root inside `container`. Pass the container when more than one may be
   * rendered; the default looks in the whole page and fails if more than one matches.
   */
  static find(container: Container = page): AppPage {
    return new AppPage(container.getByTestId('app'));
  }

  override async expectAccessible(): Promise<void> {
    await this.expectPart(this.root, 'main');
    // Level 1 is enforced by axe's page-has-heading-one rule.
    await this.expectPart(this.part('app-heading'), 'heading', en('app.name'));
    await this.expectPart(this.part('app-tagline'), 'paragraph');
  }

  /** Asserts the rendered tagline shows exactly `text`. */
  async expectTagline(text: string): Promise<void> {
    await this.expectPartText(this.part('app-tagline'), text);
  }

  /** Asserts the active `<html lang>` value (read from the document, not the component root). */
  async expectDocumentLanguage(lang: string): Promise<void> {
    await expect.poll(() => document.documentElement.lang).toBe(lang);
  }
}
