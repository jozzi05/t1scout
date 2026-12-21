import { expect } from 'vitest';
import { page, type Locator } from 'vitest/browser';

import { ComponentObject, type Container } from '../../test/component-object';

export interface TabDefinition {
  id: string;
  title: string;
}

export interface TabsFindOptions {
  testId?: string;
  label: string;
  tabs: readonly TabDefinition[];
}

export class TabsObject extends ComponentObject {
  constructor(
    root: Locator,
    private readonly testId: string,
    private readonly label: string,
    private readonly tabs: readonly TabDefinition[],
  ) {
    super(root);
  }

  static find(container: Container = page, { testId = 'tabs', label, tabs }: TabsFindOptions) {
    return new TabsObject(container.getByTestId(testId), testId, label, tabs);
  }

  private get list(): Locator {
    return this.part(`${this.testId}-list`);
  }

  private tab(id: string): Locator {
    return this.part(`${this.testId}-tab-${id}`);
  }

  private panel(id: string): Locator {
    return this.part(`${this.testId}-panel-${id}`);
  }

  async select(id: string): Promise<void> {
    await this.tab(id).click();
  }

  async expectAccessible(): Promise<void> {
    await this.expectPart(this.list, 'tablist', this.label);
    for (const tab of this.tabs) {
      await this.expectPart(this.tab(tab.id), 'tab', tab.title);
    }
  }

  async expectSelected(selectedId: string): Promise<void> {
    const selectedTab = this.tabs.find((t) => t.id === selectedId);
    if (!selectedTab) {
      throw new Error(`Unknown tab id: ${selectedId}`);
    }

    for (const tab of this.tabs) {
      const tabLocator = this.tab(tab.id);
      const panelLocator = this.panel(tab.id);
      if (tab.id === selectedId) {
        await expect.element(tabLocator).toHaveAttribute('aria-selected', 'true');
        await expect.element(tabLocator).toHaveAttribute('aria-controls');
        await expect.element(panelLocator).toBeVisible();
        await this.expectPart(panelLocator, 'tabpanel', tab.title);
      } else {
        await expect.element(tabLocator).toHaveAttribute('aria-selected', 'false');
        await expect.element(tabLocator).not.toHaveAttribute('aria-controls');
        await expect.element(panelLocator).not.toBeInTheDocument();
      }
    }
  }

  async expectPanelText(id: string, text: string): Promise<void> {
    await this.expectPartText(this.panel(id), text);
  }

  async expectTabFocused(id: string): Promise<void> {
    await expect.element(this.tab(id)).toHaveFocus();
  }

  async expectPanelFocused(id: string): Promise<void> {
    await expect.element(this.panel(id)).toHaveFocus();
  }

  async expectTabInView(id: string): Promise<void> {
    await expect.element(this.tab(id)).toBeInViewport();
  }
}
