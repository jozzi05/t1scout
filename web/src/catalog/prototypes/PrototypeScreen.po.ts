import { expect } from 'vitest';
import { page } from 'vitest/browser';

import { AlertObject } from '../../components/Alert/Alert.po';
import { AppShellObject } from '../../components/AppShell/AppShell.po';
import { GlucoseChartObject } from '../../components/GlucoseChart/GlucoseChart.po';
import { GlucoseValueObject } from '../../components/GlucoseValue/GlucoseValue.po';
import { LinkObject } from '../../components/Link/Link.po';
import { NumberFieldObject } from '../../components/NumberField/NumberField.po';
import { RadioGroupObject } from '../../components/RadioGroup/RadioGroup.po';
import { TableObject } from '../../components/Table/Table.po';
import { ComponentObject, type Container } from '../../test/component-object';
import { en } from '../../test/render';
import type { GlucoseRange } from '../../glucose/format';

/** Page object for the design prototypes (src/catalog/prototypes/, docs/design/README.md). */
export class PrototypeScreenObject extends ComponentObject {
  static find(container: Container = page): PrototypeScreenObject {
    return new PrototypeScreenObject(container.getByTestId('prototype-screen'));
  }

  private get shell(): AppShellObject {
    return AppShellObject.find(this.root);
  }

  /** The shell's landmarks (banner, `main`, skip link). */
  override async expectAccessible(): Promise<void> {
    await this.shell.expectAccessible();
  }

  /** Asserts the page title is the `h1`. */
  async expectTitle(title: string): Promise<void> {
    await this.expectPartHeading(this.root, 1, title, 'prototype-title');
  }

  /** Asserts the design direction on `<html>`: `undefined` is the default direction (no attribute). */
  expectDocumentTheme(theme: string | undefined): void {
    expect(document.documentElement.dataset.theme).toBe(theme);
  }

  chart(label: string): GlucoseChartObject {
    return GlucoseChartObject.find(this.root, { testId: 'prototype-chart', label });
  }

  /** The current value in the header of the Glucose screen. */
  current(name: string): GlucoseValueObject {
    return GlucoseValueObject.find(this.root, { testId: 'prototype-current', name });
  }

  /** The chart's "last reading" value: the same reading as the header. */
  chartLast(name: string): GlucoseValueObject {
    return GlucoseValueObject.find(this.part('prototype-chart'), {
      testId: 'glucose-chart-last',
      name,
    });
  }

  alert(testId: 'prototype-alarm' | 'prototype-stale' | 'prototype-no-data'): AlertObject {
    return AlertObject.find(this.root, { testId });
  }

  addTreatmentLink(href: string): LinkObject {
    return LinkObject.find(this.root, {
      testId: 'prototype-add-treatment',
      name: en('catalog.prototype.addTreatment'),
      href,
    });
  }

  /** Asserts the header's trend arrow and change are shown (live data). */
  async expectTrendAndDelta(delta: string): Promise<void> {
    await expect.element(this.part('prototype-trend')).toHaveRole('img');
    await this.expectPartText(this.part('prototype-delta'), delta);
  }

  /** Asserts the header shows no trend arrow and no change: old or missing data must not look current. */
  async expectNoTrendOrDelta(): Promise<void> {
    await expect.element(this.part('prototype-trend')).not.toBeInTheDocument();
    await expect.element(this.part('prototype-delta')).not.toBeInTheDocument();
  }

  /** Asserts the header shows no device values (insulin and carbs on board, pump, sensor). */
  async expectNoDeviceValues(): Promise<void> {
    await expect.element(this.part('prototype-devices')).not.toBeInTheDocument();
  }

  /** Asserts the chart summary's share of `range`, as the summary words it. */
  async expectChartShare(range: GlucoseRange, text: string): Promise<void> {
    await this.expectPartText(
      this.part('prototype-chart').getByTestId(`glucose-chart-share-${range}`),
      text,
    );
  }

  /** Asserts the chart's treatment table has no row `id` (open the chart's treatments first). */
  async expectNoChartTreatment(id: string): Promise<void> {
    await expect
      .element(this.part('prototype-chart').getByTestId(`table-row-${id}`))
      .not.toBeInTheDocument();
  }

  rangesTable(): TableObject {
    return TableObject.find(this.root, {
      testId: 'prototype-ranges-table',
      name: en('catalog.prototype.report.timeInRanges'),
      rowHeaderColumnId: 'range',
    });
  }

  unit(): RadioGroupObject {
    return RadioGroupObject.find(this.root, {
      testId: 'prototype-unit',
      label: en('catalog.prototype.settings.unit'),
    });
  }

  /** An alarm limit field of the Settings screen. */
  limit(
    testId: 'prototype-urgent-high' | 'prototype-high' | 'prototype-low' | 'prototype-urgent-low',
    label: string,
    unit: string,
  ): NumberFieldObject {
    return NumberFieldObject.find(this.root, { testId, label, unit });
  }
}
