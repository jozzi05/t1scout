import { expect } from 'vitest';
import { page, type Locator } from 'vitest/browser';

import { ComponentObject, type Container } from '../../test/component-object';
import type { DisclosureHeadingLevel } from '../Disclosure/Disclosure';
import { DisclosureObject } from '../Disclosure/Disclosure.po';
import { EmptyStateObject } from '../EmptyState/EmptyState.po';
import { GlucoseValueObject } from '../GlucoseValue/GlucoseValue.po';
import { TableObject } from '../Table/Table.po';

export interface GlucoseChartFindOptions {
  testId?: string;
  name: string;
}

export class GlucoseChartObject extends ComponentObject {
  constructor(
    root: Locator,
    private readonly testId: string,
    private readonly name: string,
  ) {
    super(root);
  }

  static find(
    container: Container = page,
    { testId = 'glucose-chart', name }: GlucoseChartFindOptions,
  ) {
    return new GlucoseChartObject(container.getByTestId(testId), testId, name);
  }

  private get summary(): Locator {
    return this.part(`${this.testId}-summary`);
  }

  private get plot(): Locator {
    return this.part(`${this.testId}-plot`);
  }

  private get legend(): Locator {
    return this.part(`${this.testId}-legend`);
  }

  readingsDisclosure(title: string): DisclosureObject {
    return DisclosureObject.find(this.root, { testId: `${this.testId}-readings`, title });
  }

  treatmentsDisclosure(title: string): DisclosureObject {
    return DisclosureObject.find(this.root, { testId: `${this.testId}-treatments`, title });
  }

  readingsTable(name: string): TableObject {
    return TableObject.find(this.root, {
      testId: `${this.testId}-readings-table`,
      name,
      rowHeaderColumnId: 'time',
    });
  }

  treatmentsTable(name: string): TableObject {
    return TableObject.find(this.root, {
      testId: `${this.testId}-treatments-table`,
      name,
      rowHeaderColumnId: 'time',
    });
  }

  lastValue(name: string): GlucoseValueObject {
    return GlucoseValueObject.find(this.root, { testId: `${this.testId}-last-value`, name });
  }

  firstValue(name: string): GlucoseValueObject {
    return GlucoseValueObject.find(this.root, { testId: `${this.testId}-first-value`, name });
  }

  lowestValue(name: string): GlucoseValueObject {
    return GlucoseValueObject.find(this.root, { testId: `${this.testId}-lowest-value`, name });
  }

  highestValue(name: string): GlucoseValueObject {
    return GlucoseValueObject.find(this.root, { testId: `${this.testId}-highest-value`, name });
  }

  emptyState(testId = 'empty-state'): EmptyStateObject {
    return EmptyStateObject.find(this.root, { testId });
  }

  async expectAccessible(): Promise<void> {
    await this.expectPart(this.root, 'figure', this.name);
  }

  async expectNoLiveRegion(): Promise<void> {
    await expect.element(this.root).not.toHaveAttribute('aria-live');
  }

  async expectPlot(): Promise<void> {
    await expect.element(this.plot).toBeInTheDocument();
    await expect.element(this.plot).toHaveAttribute('aria-hidden', 'true');
  }

  async expectNoPlot(): Promise<void> {
    await expect.element(this.plot).not.toBeInTheDocument();
  }

  async expectNoSummary(): Promise<void> {
    await expect.element(this.summary).not.toBeInTheDocument();
  }

  async expectSummaryContains(text: string): Promise<void> {
    await expect.element(this.summary).toBeVisible();
    await expect.poll(async () => (await this.summary.findElement()).textContent).toContain(text);
  }

  async expectLastTime(text: string): Promise<void> {
    await this.expectPartText(this.part(`${this.testId}-last-time`), text);
  }

  async expectLegend(name: string, labels: readonly string[]): Promise<void> {
    await this.expectPart(this.legend, 'list', name);
    for (const label of labels) {
      await expect.poll(async () => (await this.legend.findElement()).textContent).toContain(label);
    }
  }

  async expectEmpty(testId = 'empty-state'): Promise<void> {
    await this.expectAccessible();
    await this.expectNoSummary();
    await this.expectNoPlot();
    await this.emptyState(testId).expectAccessible();
  }

  async expectReadingsDisclosure(title: string, level: DisclosureHeadingLevel = 3): Promise<void> {
    await this.readingsDisclosure(title).expectAccessible(level);
  }

  async expectTreatmentsDisclosure(
    title: string,
    level: DisclosureHeadingLevel = 3,
  ): Promise<void> {
    await this.treatmentsDisclosure(title).expectAccessible(level);
  }

  async expandReadings(title: string): Promise<void> {
    await this.readingsDisclosure(title).toggle();
  }

  async expandTreatments(title: string): Promise<void> {
    await this.treatmentsDisclosure(title).toggle();
  }

  async expectNoReadingsTable(): Promise<void> {
    await expect.element(this.part(`${this.testId}-readings-table`)).not.toBeInTheDocument();
    await expect.element(this.part(`${this.testId}-readings-panel`)).not.toBeVisible();
  }
}
