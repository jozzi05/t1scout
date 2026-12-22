import { expect } from 'vitest';
import { page } from 'vitest/browser';

import { AppShellObject } from './components/AppShell/AppShell.po';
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

  get shell() {
    return AppShellObject.find(this.root);
  }

  override async expectAccessible(): Promise<void> {
    await this.shell.expectAccessible();
    await this.shell.heading(en('app.name'), 'app-heading').expectAccessible();
    await this.shell.text('app-tagline').expectAccessible();
  }

  /** Asserts the rendered tagline shows exactly `text`. */
  async expectTagline(text: string): Promise<void> {
    await this.shell.text('app-tagline').expectText(text);
  }

  /** Asserts the active `<html lang>` value (read from the document, not the component root). */
  async expectDocumentLanguage(lang: string): Promise<void> {
    await expect.poll(() => document.documentElement.lang).toBe(lang);
  }
}
