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
import { PLOT_INSET_X, PLOT_LEFT } from './plotOptions';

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

  /** Scrolls the mouse wheel up over the plot with Ctrl held (zoom in). */
  async wheelZoomIn(): Promise<void> {
    await this.waitForPlot();
    await userEvent.keyboard('{Control>}');
    await userEvent.wheel(this.surface, { direction: 'up', times: 3 });
    await userEvent.keyboard('{/Control}');
  }

  /** Scrolls the mouse wheel up over the plot without a modifier (the page's scroll, not a zoom). */
  async wheelPlain(): Promise<void> {
    await this.waitForPlot();
    await userEvent.wheel(this.surface, { direction: 'up', times: 3 });
    // A zoom would apply on the next animation frame: give it two before checking that none came.
    await nextFrame();
    await nextFrame();
  }

  /** Drags across the plot with the mouse by `dx` CSS px (positive = right, showing earlier readings). */
  async dragPlot(dx: number): Promise<void> {
    await this.waitForPlot();
    const { width } = this.surface.element().getBoundingClientRect();
    const from = width / 2 - dx / 2;
    await userEvent.dragAndDrop(this.surface, this.surface, {
      sourcePosition: { x: from, y: 60 },
      targetPosition: { x: from + dx, y: 60 },
    });
  }

  /**
   * Presses the mouse on the plot and moves it by `dx` CSS px without releasing it: a drag still in progress.
   * The events go to the element under the pointer (the plot's input layer), as a real mouse would send them.
   */
  async startPlotDrag(dx: number): Promise<void> {
    await this.waitForPlot();
    const box = this.surface.element().getBoundingClientRect();
    const x = box.left + box.width / 2 - dx / 2;
    const y = box.top + 60;
    const target = document.elementFromPoint(x, y);
    const send = (type: string, clientX: number) =>
      target?.dispatchEvent(
        new PointerEvent(type, {
          pointerId: 1,
          pointerType: 'mouse',
          button: 0,
          clientX,
          clientY: y,
          bubbles: true,
          cancelable: true,
        }),
      );
    send('pointerdown', x);
    send('pointermove', x + dx);
    await nextFrame();
    await nextFrame();
  }

  /**
   * Drags the overview slider's window by `dx` CSS px. The drop lands on the slider itself: the window moves
   * under the pointer, so it cannot be the drop target.
   */
  async dragSliderWindow(dx: number): Promise<void> {
    await this.waitForPlot();
    const slider = this.part('glucose-chart-slider');
    const windowPart = this.part('glucose-chart-slider-window');
    // A preset or button eases the window for a moment: measure where it settled.
    let previous = -1;
    await expect
      .poll(async () => {
        await nextFrame();
        const left = windowPart.element().getBoundingClientRect().left;
        const settled = left === previous;
        previous = left;
        return settled;
      })
      .toBe(true);
    const sliderBox = slider.element().getBoundingClientRect();
    const windowBox = windowPart.element().getBoundingClientRect();
    const x = windowBox.left + windowBox.width / 2 - sliderBox.left;
    await userEvent.dragAndDrop(windowPart, slider, {
      sourcePosition: { x: windowBox.width / 2, y: windowBox.height / 2 },
      targetPosition: { x: x + dx, y: sliderBox.height / 2 },
    });
  }

  /** The plot holds one uPlot (a remount, e.g. under StrictMode, left nothing behind). */
  async expectOnePlotInstance(): Promise<void> {
    await this.waitForPlot();
    expect(this.surface.element().children).toHaveLength(1);
  }

  /** Keyframe animations on the pulse ring (colour transitions do not count). */
  private pulseAnimations(): Animation[] {
    return this.part('glucose-chart-pulse')
      .element()
      .getAnimations()
      .filter((animation) => animation instanceof CSSAnimation);
  }

  /** The newest reading's ring is pulsing (a new reading arrived). */
  async expectPulse(): Promise<void> {
    await expect.poll(() => this.pulseAnimations().length).toBe(1);
  }

  async expectNoPulse(): Promise<void> {
    await this.waitForPlot();
    expect(this.pulseAnimations()).toHaveLength(0);
  }

  /** The newest reading lies outside the window: its ring (and any pulse) is not shown. */
  async expectPulseOutOfView(): Promise<void> {
    await this.waitForPlot();
    await expect.element(this.part('glucose-chart-pulse-host')).not.toBeVisible();
  }

  /** The whole tooltip card is on screen, nothing of it cut off by the viewport. */
  async expectTooltipOnScreen(): Promise<void> {
    await expect.element(this.tooltip).toBeInViewport({ ratio: 1 });
  }

  /** The pulse ran its course (its three rounds ended): it stays still afterwards. */
  async endPulse(): Promise<void> {
    this.part('glucose-chart-pulse')
      .element()
      .dispatchEvent(new AnimationEvent('animationend', { animationName: 'ping-ring' }));
    await Promise.resolve();
  }

  async expectLegendItem(id: 'night' | 'now', text: string): Promise<void> {
    await this.expectPartText(this.part(`glucose-chart-legend-${id}`), text);
  }

  /** The item is in the legend's markup but not shown (its drawing is left out in this mode). */
  async expectLegendItemHidden(id: 'night' | 'target'): Promise<void> {
    await expect.element(this.part(`glucose-chart-legend-${id}`)).not.toBeVisible();
  }

  /** Nothing of the chart is left in the document (after unmounting). */
  async expectEmptied(): Promise<void> {
    await expect.element(this.root).not.toBeInTheDocument();
  }

  async expectNoLegendItem(id: 'night' | 'now'): Promise<void> {
    await expect.element(this.part(`glucose-chart-legend-${id}`)).not.toBeInTheDocument();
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

  /** Hovers the plot at `fraction` (0–1) of its plotting area's width, e.g. over a treatment. */
  async hoverPlotAt(fraction: number): Promise<void> {
    await this.waitForPlot();
    const { width } = this.surface.element().getBoundingClientRect();
    await userEvent.hover(this.surface, {
      position: { x: PLOT_LEFT + fraction * (width - PLOT_INSET_X), y: 60 },
    });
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

  /** The readings table lists the reading `id`. */
  async expectReadingRow(id: string): Promise<void> {
    await expect.element(this.part(`glucose-chart-reading-${id}`)).toBeVisible();
  }

  /** The readings table does not list the reading `id` (it is outside the window). */
  async expectNoReadingRow(id: string): Promise<void> {
    await expect.element(this.part(`glucose-chart-reading-${id}`)).not.toBeInTheDocument();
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

function nextFrame(): Promise<void> {
  return new Promise((resolve) => {
    requestAnimationFrame(() => {
      resolve();
    });
  });
}
