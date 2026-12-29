import { StrictMode } from 'react';
import { describe, expect, onTestFinished, test, vi } from 'vitest';
import { commands } from 'vitest/browser';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { EmptyState } from '../EmptyState/EmptyState';
import { EmptyStateObject } from '../EmptyState/EmptyState.po';
import { WINDOW_EASE_MS } from './animateWindow';
import {
  BELOW_ABOVE_READINGS,
  DAY_READINGS,
  DAY_START,
  FIXTURE_END,
  GAP_READINGS,
  LONG_NOTE_TREATMENTS,
  MARKUP_NOTE_TREATMENTS,
  ONE_MINUTE_DAY_READINGS,
  SENSOR_ERROR_READINGS,
  SINGLE_READING,
  THREE_HOURS_READINGS,
  THREE_HOURS_START,
  TREATMENTS,
  TWO_WEEKS_READINGS,
  TWO_WEEKS_START,
} from './fixtures';
import { GlucoseChart, type GlucoseChartProps } from './GlucoseChart';
import { GlucoseChartObject } from './GlucoseChart.po';
import { HOUR_MS, MINUTE_MS, NIGHT_FROM_HOUR, NIGHT_TO_HOUR } from './model';

const LABEL = 'Glucose over time';
const EMPTY_TITLE = 'No readings in this time range';

type ChartProps = Omit<GlucoseChartProps, 'label' | 'emptyState' | 'unit'> &
  Partial<Pick<GlucoseChartProps, 'unit'>>;

function chart(props: ChartProps) {
  return (
    <GlucoseChart
      unit="mg/dL"
      {...props}
      label={LABEL}
      emptyState={<EmptyState title={EMPTY_TITLE} />}
    />
  );
}

async function renderChart(props: ChartProps) {
  const screen = await renderWithProviders(chart(props));
  return { ...screen, glucoseChart: GlucoseChartObject.find(screen.locator, { label: LABEL }) };
}

const day = { start: DAY_START, end: FIXTURE_END };
const threeHours = { start: THREE_HOURS_START, end: FIXTURE_END };
/** Any day's night start and end, for the legend's local times. */
const NIGHT_START = new Date(2000, 0, 1, NIGHT_FROM_HOUR).getTime();
const NIGHT_END = new Date(2000, 0, 1, NIGHT_TO_HOUR).getTime();

/** The day's readings plus one newer reading, as a live update brings it (the range moves on 5 minutes). */
function withNewReading(): ChartProps {
  return {
    readings: [...DAY_READINGS, { id: 'r-new', at: FIXTURE_END, mgdl: 120 }],
    start: DAY_START,
    end: FIXTURE_END + 5 * MINUTE_MS,
  };
}

/** The summary's time range within a day, as a reader sees it. */
function timeRange(start: number, end: number): string {
  return new Intl.DateTimeFormat('en', { hour: '2-digit', minute: '2-digit' }).formatRange(
    start,
    end,
  );
}

/** The summary's time range when the window spans days. */
function dateTimeRange(start: number, end: number): string {
  return new Intl.DateTimeFormat('en', {
    weekday: 'short',
    day: 'numeric',
    month: 'short',
    hour: '2-digit',
    minute: '2-digit',
  }).formatRange(start, end);
}

function time(at: number): string {
  return new Intl.DateTimeFormat('en', { hour: '2-digit', minute: '2-digit' }).format(at);
}

function dateTime(at: number): string {
  return new Intl.DateTimeFormat('en', {
    weekday: 'short',
    day: 'numeric',
    month: 'short',
    hour: '2-digit',
    minute: '2-digit',
  }).format(at);
}

function mgdl(value: string, range: 'urgentLow' | 'low' | 'inRange' | 'high' | 'urgentHigh') {
  return en('glucose.valueLabel', {
    value,
    unit: en('common.unit.mgdl'),
    range: en(`glucose.range.${range}`),
  });
}

describe('GlucoseChart', () => {
  test('default-mgdl: summarises 24 hours of readings in mg/dL', async () => {
    const { container, glucoseChart } = await renderChart({ readings: DAY_READINGS, ...day });
    await glucoseChart.expectAccessible();
    await glucoseChart.expectReadingCount(en('glucoseChart.readingCount', { count: 288 }));
    await glucoseChart.last(mgdl('118', 'inRange')).expectAccessible();
    await glucoseChart.expectLastTime(
      en('glucoseChart.atTime', { time: dateTime(FIXTURE_END - 5 * MINUTE_MS) }),
    );
    await glucoseChart.lowest(mgdl('48', 'urgentLow')).expectAccessible();
    await glucoseChart.highest(mgdl('265', 'urgentHigh')).expectAccessible();
    await glucoseChart.expectShare('urgent-low', 'urgent low: 6%');
    await glucoseChart.expectShare('low', 'low: 17%');
    await glucoseChart.expectShare('in-range', 'in range: 50%');
    await glucoseChart.expectShare('high', 'high: 25%');
    await glucoseChart.expectShare('urgent-high', 'urgent high: 3%');
    await glucoseChart.expectNoSensorErrors();
    await glucoseChart.expectPresetAbsent('14d');
    await glucoseChart.preset('3h').expectAccessible();
    await glucoseChart.preset('24h').expectAccessible();
    await glucoseChart.button('later').expectDisabled();
    await glucoseChart.button('zoom-out').expectDisabled();
    await glucoseChart.button('earlier').expectDisabled();
    await glucoseChart.expectNoTreatments();
    await glucoseChart.waitForPlot();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('default-mmol: shows the same readings in mmol/L', async () => {
    const { container, glucoseChart } = await renderChart({
      readings: DAY_READINGS,
      ...day,
      unit: 'mmol/L',
    });
    await glucoseChart.expectAccessible();
    await glucoseChart
      .last(
        en('glucose.valueLabel', {
          value: '6.5',
          unit: en('common.unit.mmol'),
          range: en('glucose.range.inRange'),
        }),
      )
      .expectAccessible();
    await glucoseChart.expectShare('in-range', 'in range: 50%');
    await glucoseChart.waitForPlot();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('two-weeks: opens on the last 24 hours of 14 days', async () => {
    const { container, glucoseChart } = await renderChart({
      readings: TWO_WEEKS_READINGS,
      start: TWO_WEEKS_START,
      end: FIXTURE_END,
    });
    await glucoseChart.expectAccessible();
    await glucoseChart.expectReadingCount(en('glucoseChart.readingCount', { count: 288 }));
    await glucoseChart.preset('14d').expectAccessible();
    await glucoseChart.button('zoom-out').expectEnabled();
    await glucoseChart.scrollToPlot();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('two-weeks: the 14 days preset shows the whole range', async () => {
    const { glucoseChart } = await renderChart({
      readings: TWO_WEEKS_READINGS,
      start: TWO_WEEKS_START,
      end: FIXTURE_END,
    });
    await glucoseChart.preset('14d').press();
    await glucoseChart.expectReadingCount(en('glucoseChart.readingCount', { count: 4032 }));
    await glucoseChart.expectTimeRange(dateTimeRange(TWO_WEEKS_START, FIXTURE_END));
    await glucoseChart.button('zoom-out').expectDisabled();
    await glucoseChart.waitForPlot();
    await screenshot();
  });

  test('one-minute-day: summarises 1-minute readings', async () => {
    const { container, glucoseChart } = await renderChart({
      readings: ONE_MINUTE_DAY_READINGS,
      ...day,
    });
    await glucoseChart.expectAccessible();
    await glucoseChart.expectReadingCount(en('glucoseChart.readingCount', { count: 1440 }));
    await glucoseChart.waitForPlot();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('zoomed-marks: three hours of readings fit as range shapes', async () => {
    const { container, glucoseChart } = await renderChart({
      readings: THREE_HOURS_READINGS,
      ...threeHours,
    });
    await glucoseChart.expectAccessible();
    await glucoseChart.expectReadingCount(en('glucoseChart.readingCount', { count: 36 }));
    await glucoseChart.expectTimeRange(timeRange(THREE_HOURS_START, FIXTURE_END));
    await glucoseChart.expectPresetAbsent('24h');
    await glucoseChart.scrollToPlot();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('with-treatments: lists carbs, insulin and notes in the window', async () => {
    const { container, glucoseChart } = await renderChart({
      readings: THREE_HOURS_READINGS,
      treatments: TREATMENTS,
      ...threeHours,
    });
    await glucoseChart.expectAccessible();
    await glucoseChart.treatments().expectAccessible();
    await glucoseChart.treatments().toggle();
    await glucoseChart.treatmentsTable().expectAccessible();
    await glucoseChart.treatmentsTable().expectRowOrder(['t-snack', 't-correction', 't-breakfast']);
    await glucoseChart
      .treatmentsTable()
      .expectCellText(
        't-breakfast',
        'amount',
        `${en('glucoseChart.carbsAmount', { amount: '45', unit: en('common.unit.carbs') })}, ${en(
          'glucoseChart.insulinAmount',
          { amount: '4.5', unit: en('common.unit.insulin') },
        )}`,
      );
    await glucoseChart.treatmentsTable().expectCellText('t-breakfast', 'notes', 'Breakfast');
    await glucoseChart.scrollToPlot();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('custom-thresholds: classifies by the caller thresholds', async () => {
    const { container, glucoseChart } = await renderChart({
      readings: DAY_READINGS,
      ...day,
      thresholds: { bgLow: 70, bgTargetBottom: 90, bgTargetTop: 160, bgHigh: 250 },
    });
    await glucoseChart.expectAccessible();
    await glucoseChart.highest(mgdl('265', 'urgentHigh')).expectAccessible();
    await glucoseChart.expectShare('in-range', 'in range: 44%');
    await glucoseChart.waitForPlot();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('gaps: counts only the readings that arrived', async () => {
    const { container, glucoseChart } = await renderChart({
      readings: GAP_READINGS,
      ...threeHours,
    });
    await glucoseChart.expectAccessible();
    await glucoseChart.expectReadingCount(en('glucoseChart.readingCount', { count: 24 }));
    await glucoseChart.waitForPlot();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('sensor-errors: reports sensor errors apart from readings', async () => {
    const { container, glucoseChart } = await renderChart({
      readings: SENSOR_ERROR_READINGS,
      ...threeHours,
    });
    await glucoseChart.expectAccessible();
    await glucoseChart.expectReadingCount(en('glucoseChart.readingCount', { count: 33 }));
    await glucoseChart.expectSensorErrors('3');
    await glucoseChart.waitForPlot();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('below-above-range: names readings outside the sensor range', async () => {
    const { container, glucoseChart } = await renderChart({
      readings: BELOW_ABOVE_READINGS,
      ...threeHours,
    });
    await glucoseChart.expectAccessible();
    await glucoseChart.lowest(en('glucose.belowRangeLabel')).expectAccessible();
    await glucoseChart.highest(en('glucose.aboveRangeLabel')).expectAccessible();
    await glucoseChart.waitForPlot();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('single-reading: summarises one reading', async () => {
    const { container, glucoseChart } = await renderChart({
      readings: SINGLE_READING,
      ...threeHours,
    });
    await glucoseChart.expectAccessible();
    await glucoseChart.expectReadingCount(en('glucoseChart.readingCount', { count: 1 }));
    await glucoseChart.last(mgdl('118', 'inRange')).expectAccessible();
    await glucoseChart.waitForPlot();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('stale: marks the newest reading as stale', async () => {
    const { container, glucoseChart } = await renderChart({
      readings: THREE_HOURS_READINGS,
      ...threeHours,
      isStale: true,
    });
    await glucoseChart.expectAccessible();
    await glucoseChart
      .last(
        en('glucose.valueLabelStale', {
          value: '118',
          unit: en('common.unit.mgdl'),
          range: en('glucose.range.inRange'),
        }),
      )
      .expectAccessible();
    await glucoseChart.waitForPlot();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('treatments-only: says there are no sensor readings', async () => {
    const { container, glucoseChart } = await renderChart({
      readings: [],
      treatments: TREATMENTS,
      ...threeHours,
    });
    await glucoseChart.expectAccessible();
    await glucoseChart.expectReadingCount(en('glucoseChart.noSensorReadings'));
    await glucoseChart.expectNoTimeInRange();
    await glucoseChart.expectNoLowestOrHighest();
    await glucoseChart.treatments().expectAccessible();
    await glucoseChart.waitForPlot();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('empty: shows only the caller empty state', async () => {
    const { container, locator, glucoseChart } = await renderChart({ readings: [], ...day });
    await glucoseChart.expectEmpty();
    await EmptyStateObject.find(locator).expectTitle(EMPTY_TITLE);
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('long-note: wraps a long note in the treatments table', async () => {
    const { container, glucoseChart } = await renderChart({
      readings: THREE_HOURS_READINGS,
      treatments: LONG_NOTE_TREATMENTS,
      ...threeHours,
    });
    await glucoseChart.treatments().toggle();
    await glucoseChart.treatmentsTable().expectAccessible();
    await glucoseChart.waitForPlot();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('notes are shown as text, never as markup', async () => {
    const { glucoseChart } = await renderChart({
      readings: THREE_HOURS_READINGS,
      treatments: MARKUP_NOTE_TREATMENTS,
      ...threeHours,
    });
    await glucoseChart.treatments().toggle();
    await glucoseChart
      .treatmentsTable()
      .expectCellText('t-markup', 'notes', '<b>bold</b><script>x</script>');
  });

  test('the readings table mounts only when expanded and lists the window newest first', async () => {
    const { container, glucoseChart } = await renderChart({
      readings: THREE_HOURS_READINGS,
      ...threeHours,
    });
    await glucoseChart.expectTableNotMounted();
    await glucoseChart.readings().toggle();
    await glucoseChart.readings().expectExpanded();
    await glucoseChart.readingsTable().expectAccessible();
    await glucoseChart
      .readingsTable()
      .expectCellText('r-35', 'time', time(FIXTURE_END - 5 * MINUTE_MS));
    await glucoseChart.preset('3h').press();
    await glucoseChart.button('zoom-in').press();
    await glucoseChart
      .readingsTable()
      .expectCellText('r-26', 'time', time(FIXTURE_END - 50 * MINUTE_MS));
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('an open readings table follows a drag of the plot once the drag ends', async () => {
    const { glucoseChart } = await renderChart({ readings: DAY_READINGS, ...day });
    await glucoseChart.preset('3h').press();
    await glucoseChart.readings().toggle();
    await glucoseChart.expectReadingRow('r-287');
    await glucoseChart.dragPlot(200);
    await glucoseChart.button('later').expectEnabled();
    await glucoseChart.expectNoReadingRow('r-287');
  });

  test('a plot rebuilt during a drag ends the drag, and the open table follows the window', async () => {
    const { rerender, glucoseChart } = await renderChart({ readings: DAY_READINGS, ...day });
    await glucoseChart.preset('3h').press();
    await glucoseChart.readings().toggle();
    await glucoseChart.startPlotDrag(200);
    await glucoseChart.button('later').expectEnabled();
    await glucoseChart.expectReadingRow('r-287');
    // The first treatment adds the treatment lanes, which rebuilds the plot.
    await rerender(chart({ readings: DAY_READINGS, treatments: TREATMENTS, ...day }));
    await glucoseChart.expectNoReadingRow('r-287');
  });

  test('keyboard: Tab reaches the presets and Enter applies one', async () => {
    const { glucoseChart } = await renderChart({ readings: DAY_READINGS, ...day });
    await glucoseChart.tab();
    await glucoseChart.preset('3h').expectFocused();
    await glucoseChart.pressKey('{Enter}');
    await glucoseChart.expectReadingCount(en('glucoseChart.readingCount', { count: 36 }));
    await glucoseChart.expectTimeRange(timeRange(FIXTURE_END - 3 * HOUR_MS, FIXTURE_END));
    await glucoseChart.button('reset').press();
    await glucoseChart.expectReadingCount(en('glucoseChart.readingCount', { count: 288 }));
  });

  test('earlier and later move the window by half its span, within the loaded range', async () => {
    const { glucoseChart } = await renderChart({ readings: DAY_READINGS, ...day });
    await glucoseChart.preset('3h').press();
    await glucoseChart.button('earlier').press();
    await glucoseChart.expectTimeRange(
      timeRange(FIXTURE_END - 270 * MINUTE_MS, FIXTURE_END - 90 * MINUTE_MS),
    );
    await glucoseChart.button('later').expectEnabled();
    await glucoseChart.button('later').press();
    await glucoseChart.expectTimeRange(timeRange(FIXTURE_END - 3 * HOUR_MS, FIXTURE_END));
    await glucoseChart.button('later').expectDisabled();
    await glucoseChart.button('earlier').expectFocused();
  });

  test('zoom in stops at 30 minutes and zoom out at the loaded range', async () => {
    const { glucoseChart } = await renderChart({ readings: THREE_HOURS_READINGS, ...threeHours });
    await glucoseChart.button('zoom-out').expectDisabled();
    await glucoseChart.button('zoom-in').press();
    await glucoseChart.button('zoom-in').press();
    await glucoseChart.button('zoom-in').press();
    await glucoseChart.expectReadingCount(en('glucoseChart.readingCount', { count: 6 }));
    await glucoseChart.button('zoom-in').expectDisabled();
    await glucoseChart.button('zoom-out').expectFocused();
    await glucoseChart.button('zoom-out').press();
    await glucoseChart.expectReadingCount(en('glucoseChart.readingCount', { count: 12 }));
  });

  test('the mouse wheel zooms the plot and the summary follows', async () => {
    const { glucoseChart } = await renderChart({ readings: DAY_READINGS, ...day });
    await glucoseChart.button('zoom-out').expectDisabled();
    await glucoseChart.wheelZoomIn();
    await glucoseChart.button('zoom-out').expectEnabled();
    await glucoseChart.expectTimeRangeNot(dateTimeRange(DAY_START, FIXTURE_END));
  });

  test('hovering the plot shows a tooltip that Escape closes', async () => {
    const { glucoseChart } = await renderChart({ readings: THREE_HOURS_READINGS, ...threeHours });
    await glucoseChart.hoverPlot();
    await glucoseChart.expectTooltipIncludes(en('common.unit.mgdl'));
    await glucoseChart.expectTooltipOnScreen();
    await screenshot({ viewportOnly: true });
    await glucoseChart.pressKey('{Escape}');
    await glucoseChart.expectTooltipHidden();
  });

  test('a long treatment note wraps inside the tooltip, which stays on screen', async () => {
    const note = LONG_NOTE_TREATMENTS[0]?.notes ?? '';
    const { container, glucoseChart } = await renderChart({
      readings: THREE_HOURS_READINGS,
      treatments: LONG_NOTE_TREATMENTS,
      ...threeHours,
    });
    // The note is 100 min before the end of the 3 h window.
    await glucoseChart.hoverPlotAt(80 / 180);
    await glucoseChart.expectTooltipIncludes(note);
    await glucoseChart.expectTooltipOnScreen();
    await expectNoAxeViolations(container);
    await screenshot({ viewportOnly: true });
  });

  test('pressing outside the plot closes the tooltip', async () => {
    const { glucoseChart } = await renderChart({ readings: THREE_HOURS_READINGS, ...threeHours });
    await glucoseChart.hoverPlot();
    await glucoseChart.expectTooltipIncludes(en('common.unit.mgdl'));
    await glucoseChart.preset('3h').press();
    await glucoseChart.expectTooltipHidden();
  });

  test('the window survives new readings, a moved range and a colour scheme change', async () => {
    const { rerender, glucoseChart } = await renderChart({ readings: DAY_READINGS, ...day });
    await glucoseChart.waitForPlot();
    await glucoseChart.preset('3h').press();
    await glucoseChart.button('earlier').press();
    const earlier = timeRange(FIXTURE_END - 270 * MINUTE_MS, FIXTURE_END - 90 * MINUTE_MS);
    await glucoseChart.expectTimeRange(earlier);
    await rerender(
      chart({
        readings: [...DAY_READINGS, { id: 'r-new', at: FIXTURE_END, mgdl: 120 }],
        start: DAY_START,
        end: FIXTURE_END + 5 * MINUTE_MS,
      }),
    );
    onTestFinished(() => {
      delete document.documentElement.dataset.colorScheme;
    });
    document.documentElement.dataset.colorScheme = 'dark';
    await glucoseChart.expectTimeRange(earlier);
    await glucoseChart.button('later').expectEnabled();
    await glucoseChart.wheelZoomIn();
    await glucoseChart.expectFewerReadingsThan(36);
  });

  test('now: the legend names the now line and the night shading', async () => {
    const { container, glucoseChart } = await renderChart({
      readings: DAY_READINGS,
      ...day,
      now: FIXTURE_END - HOUR_MS,
    });
    await glucoseChart.expectLegendItem(
      'night',
      en('glucoseChart.legendItem.night', { from: time(NIGHT_START), to: time(NIGHT_END) }),
    );
    await glucoseChart.expectLegendItem('now', en('glucoseChart.legendItem.now'));
    await glucoseChart.waitForPlot();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('without now, the legend has no now item', async () => {
    const { glucoseChart } = await renderChart({ readings: DAY_READINGS, ...day });
    await glucoseChart.expectNoLegendItem('now');
  });

  test('forced-colors: the tinted night and target items leave the legend', async () => {
    await commands.emulateMedia({ forcedColors: 'active' });
    onTestFinished(() => commands.emulateMedia({ forcedColors: null }));
    const { container, glucoseChart } = await renderChart({
      readings: THREE_HOURS_READINGS,
      ...threeHours,
    });
    await glucoseChart.expectLegendItemHidden('night');
    await glucoseChart.expectLegendItemHidden('target');
    await glucoseChart.waitForPlot();
    // Chromium's forced-colours emulation switches the media query but not the system colours axe reads, so
    // its contrast verdict would describe neither mode; every other rule runs.
    await expectNoAxeViolations(container, { disableRules: ['color-contrast'] });
    await screenshot();
  });

  test('dragging the plot pans the window and the summary follows', async () => {
    const { glucoseChart } = await renderChart({ readings: DAY_READINGS, ...day });
    await glucoseChart.preset('3h').press();
    await glucoseChart.button('later').expectDisabled();
    await glucoseChart.dragPlot(200);
    await glucoseChart.button('later').expectEnabled();
    await glucoseChart.expectTimeRangeNot(timeRange(FIXTURE_END - 3 * HOUR_MS, FIXTURE_END));
  });

  test('a plain mouse wheel over the plot is left to the page and does not zoom', async () => {
    const { glucoseChart } = await renderChart({ readings: DAY_READINGS, ...day });
    await glucoseChart.wheelPlain();
    await glucoseChart.button('zoom-out').expectDisabled();
    await glucoseChart.expectTimeRange(dateTimeRange(DAY_START, FIXTURE_END));
  });

  test('a preset press reports its window once', async () => {
    const onWindowCommit = vi.fn();
    const { glucoseChart } = await renderChart({ readings: DAY_READINGS, ...day, onWindowCommit });
    await glucoseChart.waitForPlot();
    await glucoseChart.preset('3h').press();
    await glucoseChart.expectTimeRange(timeRange(FIXTURE_END - 3 * HOUR_MS, FIXTURE_END));
    expect(onWindowCommit).toHaveBeenCalledExactlyOnceWith({
      start: FIXTURE_END - 3 * HOUR_MS,
      end: FIXTURE_END,
    });
  });

  test('dragging the overview window moves the summary and reports the window once, at the end', async () => {
    const onWindowCommit = vi.fn();
    const { glucoseChart } = await renderChart({ readings: DAY_READINGS, ...day, onWindowCommit });
    await glucoseChart.preset('3h').press();
    await glucoseChart.button('later').expectDisabled();
    onWindowCommit.mockClear();
    await glucoseChart.dragSliderWindow(-200);
    await glucoseChart.button('later').expectEnabled();
    await glucoseChart.expectTimeRangeNot(timeRange(FIXTURE_END - 3 * HOUR_MS, FIXTURE_END));
    expect(onWindowCommit).toHaveBeenCalledOnce();
  });

  test('under StrictMode the plot is built once and unmounts cleanly', async () => {
    const screen = await renderWithProviders(
      <StrictMode>{chart({ readings: THREE_HOURS_READINGS, ...threeHours })}</StrictMode>,
    );
    const glucoseChart = GlucoseChartObject.find(screen.locator, { label: LABEL });
    await glucoseChart.expectOnePlotInstance();
    await screen.unmount();
    await glucoseChart.expectEmptied();
  });

  test('a new reading pulses the newest reading three times, then it stays still', async () => {
    const { rerender, glucoseChart } = await renderChart({ readings: DAY_READINGS, ...day });
    await glucoseChart.expectNoPulse();
    await rerender(chart(withNewReading()));
    await glucoseChart.expectPulse();
    await glucoseChart.endPulse();
    await glucoseChart.expectNoPulse();
  });

  test('a new reading the caller marks stale does not pulse', async () => {
    const { rerender, glucoseChart } = await renderChart({ readings: DAY_READINGS, ...day });
    await glucoseChart.waitForPlot();
    await rerender(chart({ ...withNewReading(), isStale: true }));
    await glucoseChart.expectLastTime(en('glucoseChart.atTime', { time: dateTime(FIXTURE_END) }));
    await glucoseChart.expectNoPulse();
  });

  test('a new reading outside the window shows no ring or pulse', async () => {
    const { rerender, glucoseChart } = await renderChart({ readings: DAY_READINGS, ...day });
    await glucoseChart.preset('3h').press();
    await glucoseChart.button('earlier').press();
    await glucoseChart.expectTimeRange(
      timeRange(FIXTURE_END - 4.5 * HOUR_MS, FIXTURE_END - 1.5 * HOUR_MS),
    );
    await rerender(chart(withNewReading()));
    await glucoseChart.expectTimeRange(
      timeRange(FIXTURE_END - 4.5 * HOUR_MS, FIXTURE_END - 1.5 * HOUR_MS),
    );
    await glucoseChart.expectPulseOutOfView();
  });

  test('a drag during a preset transition stops it where the drag leaves the window', async () => {
    const { glucoseChart } = await renderChart({
      readings: TWO_WEEKS_READINGS,
      start: TWO_WEEKS_START,
      end: FIXTURE_END,
    });
    await glucoseChart.preset('3h').press();
    await glucoseChart.button('later').expectDisabled();
    await glucoseChart.preset('24h').press();
    await glucoseChart.dragPlot(200);
    // Longer than the transition: had it kept running, it would end on the latest 24 h and disable Later.
    await new Promise((resolve) => setTimeout(resolve, 2 * WINDOW_EASE_MS));
    await glucoseChart.button('later').expectEnabled();
  });

  test('reduced-motion: a new reading does not pulse', async () => {
    await commands.emulateMedia({ reducedMotion: 'reduce' });
    onTestFinished(() => commands.emulateMedia({ reducedMotion: null }));
    const { rerender, glucoseChart } = await renderChart({ readings: DAY_READINGS, ...day });
    await glucoseChart.waitForPlot();
    await rerender(chart(withNewReading()));
    await glucoseChart.expectLastTime(en('glucoseChart.atTime', { time: dateTime(FIXTURE_END) }));
    await glucoseChart.expectNoPulse();
  });
});
