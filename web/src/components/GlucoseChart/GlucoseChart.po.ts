import { expect } from 'vitest';
import { page, userEvent, type Locator } from 'vitest/browser';

import { en } from '../../test/render';
import { ComponentObject, type Container } from '../../test/component-object';
import { ButtonObject } from '../Button/Button.po';
import { DisclosureObject } from '../Disclosure/Disclosure.po';
import { GlucoseValueObject } from '../GlucoseValue/GlucoseValue.po';
import { TableObject } from '../Table/Table.po';
import type { GlucoseRange } from '../../glucose/format';
import type { PresetId } from './model';

export interface GlucoseChartFindOptions {
  testId?: string;
  label: string;
}

const PLOT = 'glucose-chart-plot';

type WindowButton = 'reset' | 'earlier' | 'later' | 'zoom-in' | 'zoom-out';
const WINDOW_BUTTON_NAMES = {
  reset: 'glucoseChart.reset',
  earlier: 'glucoseChart.earlier',
  later: 'glucoseChart.later',
  'zoom-in': 'glucoseChart.zoomIn',
  'zoom-out': 'glucoseChart.zoomOut',
} as const;

export class GlucoseChartObject extends ComponentObject {
  constructor(
    root: Locator,
    private readonly label: string,
  ) {
    super(root);
  }

  static find(
    container: Container = page,
    { testId = 'glucose-chart', label }: GlucoseChartFindOptions,
  ) {
    return new GlucoseChartObject(container.getByTestId(testId), label);
  }

  private get plot(): Locator {
    return this.part(PLOT);
  }

  /** The chart's own element: present once its code has loaded and the chart is set up. */
  private get surface(): Locator {
    return this.part(`${PLOT}-surface`);
  }

  private get tooltip(): Locator {
    return this.part('glucose-chart-tooltip');
  }

  preset(id: PresetId): ButtonObject {
    return ButtonObject.find(this.root, {
      testId: `glucose-chart-preset-${id}`,
      name: en(`glucoseChart.preset.${id}`),
    });
  }

  button(id: WindowButton): ButtonObject {
    return ButtonObject.find(this.root, {
      testId: `glucose-chart-${id}`,
      name: en(WINDOW_BUTTON_NAMES[id]),
    });
  }

  last(name: string): GlucoseValueObject {
    return GlucoseValueObject.find(this.root, { testId: 'glucose-chart-last', name });
  }

  lowest(name: string): GlucoseValueObject {
    return GlucoseValueObject.find(this.root, { testId: 'glucose-chart-lowest', name });
  }

  highest(name: string): GlucoseValueObject {
    return GlucoseValueObject.find(this.root, { testId: 'glucose-chart-highest', name });
  }

  readings(): DisclosureObject {
    return DisclosureObject.find(this.root, {
      testId: 'glucose-chart-readings',
      title: en('glucoseChart.readingsTitle'),
    });
  }

  readingsTable(): TableObject {
    return TableObject.find(this.root, {
      testId: 'glucose-chart-readings-table',
      name: en('glucoseChart.readingsTitle'),
      rowHeaderColumnId: 'time',
    });
  }

  treatments(): DisclosureObject {
    return DisclosureObject.find(this.root, {
      testId: 'glucose-chart-treatments',
      title: en('glucoseChart.treatmentsTitle'),
    });
  }

  treatmentsTable(): TableObject {
    return TableObject.find(this.root, {
      testId: 'glucose-chart-treatments-table',
      name: en('glucoseChart.treatmentsTitle'),
      rowHeaderColumnId: 'time',
    });
  }

  async pressKey(key: string): Promise<void> {
    await userEvent.keyboard(key);
  }

  async tab(): Promise<void> {
    await userEvent.tab();
  }

  async waitForPlot(): Promise<void> {
    await expect.element(this.surface).toBeInTheDocument();
  }

  /** Scrolls the mouse wheel up over the plot (zoom in). */
  async wheelZoomIn(): Promise<void> {
    await this.waitForPlot();
    await userEvent.wheel(this.surface, { direction: 'up', times: 3 });
  }

  /** Scrolls the plot into view, e.g. before a screenshot on a phone. */
  async scrollToPlot(): Promise<void> {
    await this.waitForPlot();
    this.plot.element().scrollIntoView({ block: 'center' });
  }

  async hoverPlot(): Promise<void> {
    await this.waitForPlot();
    await userEvent.hover(this.surface);
  }

  async expectAccessible(): Promise<void> {
    await this.expectPart(this.root, 'figure', this.label);
    await expect.element(this.plot).toHaveAttribute('aria-hidden', 'true');
    await this.expectPart(this.part('glucose-chart-legend'), 'list', en('glucoseChart.legend'));
    await this.expectPart(this.part('glucose-chart-presets'), 'group', en('glucoseChart.presets'));
    await this.expectPart(
      this.part('glucose-chart-navigation'),
      'group',
      en('glucoseChart.navigation'),
    );
  }

  /** Only the caller's empty state: no summary, controls or plot. */
  async expectEmpty(): Promise<void> {
    await this.expectPart(this.root, 'figure', this.label);
    await expect.element(this.part('glucose-chart-summary')).not.toBeInTheDocument();
    await expect.element(this.plot).not.toBeInTheDocument();
  }

  async expectTimeRange(text: string): Promise<void> {
    await this.expectPartText(this.part('glucose-chart-time-range'), text);
  }

  async expectTimeRangeNot(text: string): Promise<void> {
    await expect.element(this.part('glucose-chart-time-range')).not.toHaveTextContent(text);
  }

  async expectReadingCount(text: string): Promise<void> {
    await this.expectPartText(this.part('glucose-chart-reading-count'), text);
  }

  /** Fewer readings than `count` in the window (the exact number depends on the gesture). */
  async expectFewerReadingsThan(count: number): Promise<void> {
    await expect
      .poll(async () =>
        Number.parseInt(
          (await this.part('glucose-chart-reading-count').findElement()).textContent,
          10,
        ),
      )
      .toBeLessThan(count);
  }

  async expectLastTime(text: string): Promise<void> {
    await this.expectPartText(this.part('glucose-chart-last-time'), text);
  }

  async expectShare(range: GlucoseRange, text: string): Promise<void> {
    await this.expectPartText(this.part(`glucose-chart-share-${range}`), text);
  }

  async expectNoTimeInRange(): Promise<void> {
    await expect.element(this.part('glucose-chart-time-in-range')).not.toBeInTheDocument();
  }

  async expectSensorErrors(text: string): Promise<void> {
    await this.expectPartText(this.part('glucose-chart-sensor-errors'), text);
  }

  async expectNoSensorErrors(): Promise<void> {
    await expect.element(this.part('glucose-chart-sensor-errors')).not.toBeInTheDocument();
  }

  async expectNoLowestOrHighest(): Promise<void> {
    await expect.element(this.part('glucose-chart-lowest')).not.toBeInTheDocument();
    await expect.element(this.part('glucose-chart-highest')).not.toBeInTheDocument();
  }

  async expectPresetAbsent(id: PresetId): Promise<void> {
    await expect.element(this.part(`glucose-chart-preset-${id}`)).not.toBeInTheDocument();
  }

  async expectNoTreatments(): Promise<void> {
    await expect.element(this.part('glucose-chart-treatments')).not.toBeInTheDocument();
  }

  async expectTableNotMounted(): Promise<void> {
    await expect.element(this.part('glucose-chart-readings-table')).not.toBeInTheDocument();
  }

  /** The tooltip is visible and its text includes `text` (which reading depends on the pointer). */
  async expectTooltipIncludes(text: string): Promise<void> {
    await expect.element(this.tooltip).toBeVisible();
    await expect.poll(async () => (await this.tooltip.findElement()).textContent).toContain(text);
  }

  async expectTooltipHidden(): Promise<void> {
    await expect.element(this.tooltip).not.toBeVisible();
  }

  /** The plot area shows the "chart unavailable" message; the summary stays. */
  async expectUnavailable(): Promise<void> {
    const unavailable = this.part(`${PLOT}-unavailable`);
    await expect.element(unavailable).toBeVisible();
    await expect.element(unavailable).toHaveTextContent(en('chart.unavailable'));
    await expect.element(this.part('glucose-chart-summary')).toBeVisible();
  }
}
