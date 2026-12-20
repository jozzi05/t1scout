import type { Locator } from 'vitest/browser';
import { page } from 'vitest/browser';

import { ComponentObject } from '../test/component-object';
import { en } from '../test/render';
import { toKebabCase } from './entry';

/** Page object for the dev-only `CatalogPage` (`/dev/components`). */
export class CatalogPageObject extends ComponentObject {
  /** Locates the rendered `CatalogPage` root in the current page. */
  static find(): CatalogPageObject {
    return new CatalogPageObject(page.getByTestId('catalog-page'));
  }

  override async expectAccessible(): Promise<void> {
    await this.expectPart(this.root, 'main');
    await this.expectPart(this.part('catalog-heading'), 'heading', en('catalog.title'));
  }

  /** Returns the empty-state paragraph locator. */
  empty(): Locator {
    return this.part('catalog-empty');
  }

  /** Returns the labelled section locator for a component entry. */
  entry(name: string): Locator {
    return this.part(`catalog-entry-${toKebabCase(name)}`);
  }

  /** Returns the heading locator of a component entry. */
  entryHeading(name: string): Locator {
    return this.part(`catalog-entry-heading-${toKebabCase(name)}`);
  }

  /** Returns the heading locator of a specific state of a component entry. */
  stateHeading(name: string, id: string): Locator {
    return this.part(`catalog-state-heading-${toKebabCase(name)}-${id}`);
  }

  /** Returns the labelled section locator for a specific state of a component entry. */
  state(name: string, id: string): Locator {
    return this.part(`catalog-state-${toKebabCase(name)}-${id}`);
  }
}
