import { expect } from 'vitest';
import { page } from 'vitest/browser';

import { LinkObject } from '../components/Link/Link.po';
import { ComponentObject, type Container } from '../test/component-object';
import { en } from '../test/render';
import { CATALOG_PATH } from './route';

/** Page object for the dev-only `CatalogStatePreview` (`/dev/components/<entry>/<state>`). */
export class CatalogStatePreviewObject extends ComponentObject {
  static find(container: Container = page): CatalogStatePreviewObject {
    return new CatalogStatePreviewObject(container.getByTestId('catalog-state-preview'));
  }

  static findNotFound(container: Container = page): CatalogStatePreviewObject {
    return new CatalogStatePreviewObject(container.getByTestId('catalog-state-preview-not-found'));
  }

  override async expectAccessible(): Promise<void> {
    await expect.element(this.root).toBeVisible();
  }

  /** Asserts the preview root is present and renders exactly `text`. */
  async expectShowsState(text: string): Promise<void> {
    await this.expectAccessible();
    await this.expectPartText(this.root, text);
  }

  /** Asserts the not-found page landmark, heading, message, and link back to the catalog. */
  async expectNotFound(): Promise<void> {
    await this.expectPart(this.root, 'main');
    await this.expectPart(
      this.part('catalog-state-preview-not-found-title'),
      'heading',
      en('catalog.previewNotFoundTitle'),
    );
    const message = this.part('catalog-state-preview-not-found-message');
    await this.expectPart(message, 'paragraph');
    await this.expectPartText(message, en('catalog.previewNotFound'));
    await this.backLink().expectAccessible();
  }

  backLink(): LinkObject {
    return LinkObject.find(this.root, {
      testId: 'catalog-state-preview-back-link',
      name: en('catalog.backToCatalog'),
      href: CATALOG_PATH,
    });
  }
}
