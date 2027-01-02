import { expect, onTestFinished } from 'vitest';
import type { Locator } from 'vitest/browser';
import { page } from 'vitest/browser';

import { LinkObject } from '../components/Link/Link.po';
import { RadioGroupObject } from '../components/RadioGroup/RadioGroup.po';
import { ComponentObject, type Container } from '../test/component-object';
import { en } from '../test/render';
import { catalogStatePreviewPath, toKebabCase } from './entry';
import { applyCatalogTheme, withCatalogTheme, type CatalogTheme } from './theme';

/**
 * Starts the test at an address with `search` (for example `?theme=warm`), as a catalog link would. The address
 * and the document's direction are restored when the test ends.
 */
export function startCatalogAt(search: string): void {
  const previous = window.location.href;
  window.history.replaceState(window.history.state, '', search);
  onTestFinished(() => {
    window.history.replaceState(window.history.state, '', previous);
    applyCatalogTheme('calm');
  });
}

/** Asserts the direction selected on `<html>` (`undefined`: the default, which sets no attribute). */
export function expectDocumentTheme(theme: Exclude<CatalogTheme, 'calm'> | undefined): void {
  expect(document.documentElement.dataset.theme).toBe(theme);
}

/** Asserts the address carries `?theme=<theme>`, or no theme for `undefined`. */
export function expectAddressTheme(theme: Exclude<CatalogTheme, 'calm'> | undefined): void {
  expect(new URLSearchParams(window.location.search).get('theme')).toBe(theme ?? null);
}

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
    await this.expectPartHeading(this.root, 1, en('catalog.title'), 'catalog-heading');
  }

  /** Asserts the empty state is shown with its message. */
  async expectEmptyState(): Promise<void> {
    await this.expectPart(this.empty(), 'paragraph');
    await this.expectPartText(this.empty(), en('catalog.empty'));
  }

  /** Asserts the empty state is not shown. */
  async expectNoEmptyState(): Promise<void> {
    await expect.element(this.empty()).not.toBeInTheDocument();
  }

  /** Asserts a component entry is a region named after the component, with a matching heading. */
  async expectEntry(name: string): Promise<void> {
    await this.expectPart(this.entry(name), 'region', name);
    await this.expectPartHeading(
      this.entry(name),
      2,
      name,
      `catalog-entry-heading-${toKebabCase(name)}`,
    );
  }

  /** Asserts a state of a component entry is a region named `<name> <id>`, with a heading named `<id>`. */
  async expectState(name: string, id: string): Promise<void> {
    await this.expectPart(this.state(name, id), 'region', `${name} ${id}`);
    await this.expectPartHeading(
      this.state(name, id),
      3,
      id,
      `catalog-state-heading-${toKebabCase(name)}-${id}`,
    );
  }

  /** Asserts the rendered content of a state of a component entry shows exactly `text`. */
  async expectStateHasText(name: string, id: string, text: string): Promise<void> {
    await this.expectPartText(this.stateContent(name, id), text);
  }

  /**
   * Locates the full-page preview link for a full-page state of a component entry; it carries the design
   * direction (`theme`, default `calm`).
   */
  fullPagePreviewLink(name: string, id: string, theme: CatalogTheme = 'calm'): LinkObject {
    return LinkObject.find(this.root, {
      testId: `catalog-open-full-page-${toKebabCase(name)}-${id}`,
      name: en('catalog.openFullPagePreview'),
      href: withCatalogTheme(catalogStatePreviewPath(name, id), theme),
    });
  }

  /** The design-direction switcher at the top of the page. */
  themeSwitcher(): RadioGroupObject {
    return RadioGroupObject.find(this.root, {
      testId: 'catalog-theme',
      label: en('catalog.theme.label'),
    });
  }

  /** Asserts the switcher: a horizontal radio group with its name, description, three directions and
   * the two component-variable demos. */
  async expectThemeSwitcher(checked: CatalogTheme): Promise<void> {
    const switcher = this.themeSwitcher();
    await switcher.expectAccessible({
      orientation: 'horizontal',
      description: en('catalog.theme.description'),
    });
    await switcher.expectOptionAccessible('calm', {
      name: en('catalog.theme.calm'),
      checked: checked === 'calm',
    });
    await switcher.expectOptionAccessible('signal', {
      name: en('catalog.theme.signal'),
      checked: checked === 'signal',
    });
    await switcher.expectOptionAccessible('warm', {
      name: en('catalog.theme.warm'),
      checked: checked === 'warm',
    });
    await switcher.expectOptionAccessible('example', {
      name: en('catalog.theme.example'),
      checked: checked === 'example',
    });
    await switcher.expectOptionAccessible('round-buttons', {
      name: en('catalog.theme.roundButtons'),
      checked: checked === 'round-buttons',
    });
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

  private state(name: string, id: string): Locator {
    return this.part(`catalog-state-${toKebabCase(name)}-${id}`);
  }

  private stateContent(name: string, id: string): Locator {
    return this.part(`catalog-state-content-${toKebabCase(name)}-${id}`);
  }
}
