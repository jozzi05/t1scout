import { expect } from 'vitest';
import type { Locator } from 'vitest/browser';
import { page } from 'vitest/browser';

import { ComponentObject, type Container } from '../test/component-object';
import { en } from '../test/render';
import { toKebabCase } from './entry';

/** Page object for the dev-only `CatalogPage` (`/dev/components`). */
export class CatalogPageObject extends ComponentObject {
  /**
   * Locates the rendered `CatalogPage` inside `container`. Pass the container when more than one may be
   * rendered; the default looks in the whole page and fails if more than one matches.
   */
  static find(container: Container = page): CatalogPageObject {
    return new CatalogPageObject(container.getByTestId('catalog-page'));
  }

  override async expectAccessible(): Promise<void> {
    await this.expectPart(this.root, 'main');
    await this.expectPart(this.part('catalog-heading'), 'heading', en('catalog.title'));
  }

  /** Asserts the empty state is shown with its message. */
  async expectEmptyState(): Promise<void> {
    await this.expectPart(this.empty(), 'paragraph');
    await expect.element(this.empty()).toHaveTextContent(en('catalog.empty'));
  }

  /** Asserts the empty state is not shown. */
  async expectNoEmptyState(): Promise<void> {
    await expect.element(this.empty()).not.toBeInTheDocument();
  }

  /** Asserts a component entry is a region named after the component, with a matching heading. */
  async expectEntry(name: string): Promise<void> {
    await this.expectPart(this.entry(name), 'region', name);
    await this.expectPart(this.entryHeading(name), 'heading', name);
  }

  /** Asserts a state of a component entry is a region named `<name> <id>`, with a heading named `<id>`. */
  async expectState(name: string, id: string): Promise<void> {
    await this.expectPart(this.state(name, id), 'region', `${name} ${id}`);
    await this.expectPart(this.stateHeading(name, id), 'heading', id);
  }

  /** Asserts the rendered content of a state of a component entry shows `text`. */
  async expectStateHasText(name: string, id: string, text: string): Promise<void> {
    await expect.element(this.stateContent(name, id)).toHaveTextContent(text);
  }

  /** Asserts the entries appear in the given order (at least two names). */
  async expectEntryOrder(names: string[]): Promise<void> {
    const [first, ...rest] = names;
    if (first === undefined || rest.length === 0) {
      throw new Error('expectEntryOrder needs at least two names');
    }
    let previous = await this.entry(first).findElement();
    for (const name of rest) {
      const next = await this.entry(name).findElement();
      expect(
        previous.compareDocumentPosition(next) & Node.DOCUMENT_POSITION_FOLLOWING,
        `${name} should come after the previous entry`,
      ).toBeTruthy();
      previous = next;
    }
  }

  private empty(): Locator {
    return this.part('catalog-empty');
  }

  private entry(name: string): Locator {
    return this.part(`catalog-entry-${toKebabCase(name)}`);
  }

  private entryHeading(name: string): Locator {
    return this.part(`catalog-entry-heading-${toKebabCase(name)}`);
  }

  private state(name: string, id: string): Locator {
    return this.part(`catalog-state-${toKebabCase(name)}-${id}`);
  }

  private stateContent(name: string, id: string): Locator {
    return this.part(`catalog-state-content-${toKebabCase(name)}-${id}`);
  }

  private stateHeading(name: string, id: string): Locator {
    return this.part(`catalog-state-heading-${toKebabCase(name)}-${id}`);
  }
}
