import { describe, onTestFinished, test } from 'vitest';
import { commands, userEvent } from 'vitest/browser';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { EmptyState } from '../EmptyState/EmptyState';
import {
  BASE_END_12H,
  BASE_END_24H,
  BASE_END_2H,
  BASE_END_3H,
  BASE_END_6H,
  BASE_START,
  BELOW_ABOVE_READINGS,
  DEFAULT_3H_READINGS,
  GAPS_READINGS,
  LONG_NOTE_TREATMENTS,
  MEAL_BOLUS_TREATMENTS,
  RANGE_12H_READINGS,
  RANGE_24H_READINGS,
  RANGE_2H_READINGS,
  RANGE_6H_READINGS,
  SAMPLE_TREATMENTS,
  SENSOR_ERRORS_READINGS,
  SINGLE_READING,
  WITH_MBG_READINGS,
} from './fixtures';
import { GlucoseChart } from './GlucoseChart';
import { GlucoseChartObject } from './GlucoseChart.po';

const CHART_LABEL = en('glucoseChart.readings');
const LEGEND_LABEL = en('glucoseChart.legend');
const READINGS_TABLE_LABEL = en('glucoseChart.readingsTable');
const TREATMENTS_TABLE_LABEL = en('glucoseChart.treatmentsTable');

const LEGEND_ITEMS: readonly string[] = [
  en('glucose.range.urgentLow'),
  en('glucose.range.low'),
  en('glucose.range.inRange'),
  en('glucose.range.high'),
  en('glucose.range.urgentHigh'),
  en('glucose.belowRangeLabel'),
  en('glucose.aboveRangeLabel'),
  en('glucoseChart.marker.meter'),
  en('glucoseChart.marker.carbs'),
  en('glucoseChart.marker.insulin'),
  en('glucoseChart.marker.note'),
];

function sampleEmptyState() {
  return (
    <EmptyState title={en('catalog.sample.emptyStateTitle')}>
      {en('catalog.sample.emptyStateBody')}
    </EmptyState>
  );
}

function formatClock(at: number): string {
  return new Intl.DateTimeFormat('en', { hour: 'numeric', minute: '2-digit' }).format(new Date(at));
}

describe('GlucoseChart', () => {
  test('default-mgdl: renders 3h series in mg/dL accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseChart
        readings={DEFAULT_3H_READINGS}
        start={BASE_START}
        end={BASE_END_3H}
        unit="mg/dL"
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    const chart = GlucoseChartObject.find(locator, { name: CHART_LABEL });
    await chart.expectAccessible();
    await chart.expectPlot();
    await chart.expectSummaryContains(en('glucoseChart.readingCount', { count: 36 }));
    await chart.expectLegend(LEGEND_LABEL, LEGEND_ITEMS);
    await chart
      .lastValue(
        en('glucose.valueLabel', {
          value: '118',
          unit: en('glucose.unit.mgdl'),
          range: en('glucose.range.inRange'),
        }),
      )
      .expectAccessible();

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('default-mmol: renders 3h series in mmol/L with converted summary values', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseChart
        readings={DEFAULT_3H_READINGS}
        start={BASE_START}
        end={BASE_END_3H}
        unit="mmol/L"
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    const chart = GlucoseChartObject.find(locator, { name: CHART_LABEL });
    await chart.expectAccessible();
    await chart.expectPlot();
    await chart.expectLegend(LEGEND_LABEL, LEGEND_ITEMS);
    await chart
      .lastValue(
        en('glucose.valueLabel', {
          value: '6.5',
          unit: en('glucose.unit.mmol'),
          range: en('glucose.range.inRange'),
        }),
      )
      .expectAccessible();

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('range-2h: renders 2h window accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseChart
        readings={RANGE_2H_READINGS}
        start={BASE_START}
        end={BASE_END_2H}
        unit="mg/dL"
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    const chart = GlucoseChartObject.find(locator, { name: CHART_LABEL });
    await chart.expectAccessible();
    await chart.expectPlot();
    await chart.expectSummaryContains(en('glucoseChart.readingCount', { count: 24 }));
    await chart.expectLegend(LEGEND_LABEL, LEGEND_ITEMS);

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('range-6h: renders 6h window accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseChart
        readings={RANGE_6H_READINGS}
        start={BASE_START}
        end={BASE_END_6H}
        unit="mg/dL"
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    const chart = GlucoseChartObject.find(locator, { name: CHART_LABEL });
    await chart.expectAccessible();
    await chart.expectPlot();
    await chart.expectSummaryContains(en('glucoseChart.readingCount', { count: 72 }));
    await chart.expectLegend(LEGEND_LABEL, LEGEND_ITEMS);

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('range-12h: renders 12h window accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseChart
        readings={RANGE_12H_READINGS}
        start={BASE_START}
        end={BASE_END_12H}
        unit="mg/dL"
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    const chart = GlucoseChartObject.find(locator, { name: CHART_LABEL });
    await chart.expectAccessible();
    await chart.expectPlot();
    await chart.expectSummaryContains(en('glucoseChart.readingCount', { count: 144 }));
    await chart.expectLegend(LEGEND_LABEL, LEGEND_ITEMS);

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('range-24h: renders 24h of 1-minute data with count 1440', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseChart
        readings={RANGE_24H_READINGS}
        start={BASE_START}
        end={BASE_END_24H}
        unit="mg/dL"
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    const chart = GlucoseChartObject.find(locator, { name: CHART_LABEL });
    await chart.expectAccessible();
    await chart.expectPlot();
    await chart.expectSummaryContains(en('glucoseChart.readingCount', { count: 1440 }));
    await chart.expectLegend(LEGEND_LABEL, LEGEND_ITEMS);

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('with-treatments: expands treatments table', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseChart
        readings={DEFAULT_3H_READINGS}
        treatments={SAMPLE_TREATMENTS}
        start={BASE_START}
        end={BASE_END_3H}
        unit="mg/dL"
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    const chart = GlucoseChartObject.find(locator, { name: CHART_LABEL });
    await chart.expectAccessible();
    await chart.expectPlot();
    await chart.expectLegend(LEGEND_LABEL, LEGEND_ITEMS);
    await chart.expectTreatmentsDisclosure(TREATMENTS_TABLE_LABEL);
    await chart.expandTreatments(TREATMENTS_TABLE_LABEL);

    const table = chart.treatmentsTable(TREATMENTS_TABLE_LABEL);
    await table.expectAccessible();
    await table.expectRowCount(3);
    await table.expectCellText('t-carbs', 'amount', `45 ${en('unit.carbs')}`);
    await table.expectCellText('t-insulin', 'amount', `3.5 ${en('unit.insulin')}`);
    await table.expectCellText('t-note', 'notes', 'Walked after breakfast');

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('meal-bolus: lists carbs and insulin with units in one row', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseChart
        readings={DEFAULT_3H_READINGS}
        treatments={MEAL_BOLUS_TREATMENTS}
        start={BASE_START}
        end={BASE_END_3H}
        unit="mg/dL"
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    const chart = GlucoseChartObject.find(locator, { name: CHART_LABEL });
    await chart.expectAccessible();
    await chart.expectPlot();
    await chart.expectLegend(LEGEND_LABEL, LEGEND_ITEMS);
    await chart.expandTreatments(TREATMENTS_TABLE_LABEL);

    const table = chart.treatmentsTable(TREATMENTS_TABLE_LABEL);
    await table.expectAccessible();
    await table.expectRowCount(1);
    await table.expectCellText(
      't-meal',
      'amount',
      `60 ${en('unit.carbs')}, 4.5 ${en('unit.insulin')}`,
    );
    await table.expectCellText('t-meal', 'notes', 'Pasta lunch');

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('with-mbg: shows meter count in summary and meter source in readings table', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseChart
        readings={WITH_MBG_READINGS}
        start={BASE_START}
        end={BASE_END_3H}
        unit="mg/dL"
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    const chart = GlucoseChartObject.find(locator, { name: CHART_LABEL });
    await chart.expectAccessible();
    await chart.expectPlot();
    await chart.expectSummaryContains(en('glucoseChart.meterReadingCount', { count: 2 }));
    await chart.expectLegend(LEGEND_LABEL, LEGEND_ITEMS);
    await chart.expandReadings(READINGS_TABLE_LABEL);

    const table = chart.readingsTable(READINGS_TABLE_LABEL);
    await table.expectAccessible();
    await table.expectCellText('mbg-1', 'source', en('glucoseChart.source.meter'));
    await table.expectCellText('s-0', 'source', en('glucoseChart.source.sensor'));

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('custom-thresholds: renders with non-default thresholds', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseChart
        readings={DEFAULT_3H_READINGS}
        start={BASE_START}
        end={BASE_END_3H}
        unit="mg/dL"
        thresholds={{ bgLow: 70, bgTargetBottom: 90, bgTargetTop: 160, bgHigh: 250 }}
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    const chart = GlucoseChartObject.find(locator, { name: CHART_LABEL });
    await chart.expectAccessible();
    await chart.expectPlot();
    await chart.expectLegend(LEGEND_LABEL, LEGEND_ITEMS);

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('gaps: renders series with missing interval accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseChart
        readings={GAPS_READINGS}
        start={BASE_START}
        end={BASE_END_3H}
        unit="mg/dL"
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    const chart = GlucoseChartObject.find(locator, { name: CHART_LABEL });
    await chart.expectAccessible();
    await chart.expectPlot();
    await chart.expectSummaryContains(en('glucoseChart.readingCount', { count: 24 }));
    await chart.expectLegend(LEGEND_LABEL, LEGEND_ITEMS);

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('sensor-errors: counts sensor errors and nulls in summary', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseChart
        readings={SENSOR_ERRORS_READINGS}
        start={BASE_START}
        end={BASE_END_3H}
        unit="mg/dL"
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    const chart = GlucoseChartObject.find(locator, { name: CHART_LABEL });
    await chart.expectAccessible();
    await chart.expectPlot();
    await chart.expectSummaryContains(en('glucoseChart.sensorErrorCount', { count: 2 }));
    await chart.expectLegend(LEGEND_LABEL, LEGEND_ITEMS);

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('below-above-range: shows below/above sensor range wording in summary', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseChart
        readings={BELOW_ABOVE_READINGS}
        start={BASE_START}
        end={BASE_END_3H}
        unit="mg/dL"
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    const chart = GlucoseChartObject.find(locator, { name: CHART_LABEL });
    await chart.expectAccessible();
    await chart.expectPlot();
    await chart.expectLegend(LEGEND_LABEL, LEGEND_ITEMS);
    await chart.lowestValue(en('glucose.belowRangeLabel')).expectAccessible();
    await chart.highestValue(en('glucose.aboveRangeLabel')).expectAccessible();

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('single-reading: renders a single SGV accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseChart
        readings={SINGLE_READING}
        start={BASE_START}
        end={BASE_END_3H}
        unit="mg/dL"
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    const chart = GlucoseChartObject.find(locator, { name: CHART_LABEL });
    await chart.expectAccessible();
    await chart.expectPlot();
    await chart.expectSummaryContains(en('glucoseChart.readingCount', { count: 1 }));
    await chart.expectLegend(LEGEND_LABEL, LEGEND_ITEMS);

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('empty: renders caller EmptyState with no summary and no plot', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseChart
        readings={[]}
        start={BASE_START}
        end={BASE_END_3H}
        unit="mg/dL"
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    const chart = GlucoseChartObject.find(locator, { name: CHART_LABEL });
    await chart.expectEmpty();

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('treatments-only: shows no sensor readings summary item', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseChart
        readings={[]}
        treatments={SAMPLE_TREATMENTS}
        start={BASE_START}
        end={BASE_END_3H}
        unit="mg/dL"
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    const chart = GlucoseChartObject.find(locator, { name: CHART_LABEL });
    await chart.expectAccessible();
    await chart.expectPlot();
    await chart.expectSummaryContains(en('glucoseChart.noSensorReadings'));
    await chart.expectLegend(LEGEND_LABEL, LEGEND_ITEMS);

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('stale: shows stale wording on the last SGV value', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseChart
        readings={DEFAULT_3H_READINGS}
        start={BASE_START}
        end={BASE_END_3H}
        unit="mg/dL"
        isStale
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    const chart = GlucoseChartObject.find(locator, { name: CHART_LABEL });
    await chart.expectAccessible();
    await chart.expectPlot();
    await chart.expectLegend(LEGEND_LABEL, LEGEND_ITEMS);
    await chart
      .lastValue(
        en('glucose.valueLabelStale', {
          value: '118',
          unit: en('glucose.unit.mgdl'),
          range: en('glucose.range.inRange'),
        }),
      )
      .expectAccessible();

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('long-note: expands treatments and checks wrapping without horizontal overflow', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseChart
        readings={DEFAULT_3H_READINGS}
        treatments={LONG_NOTE_TREATMENTS}
        start={BASE_START}
        end={BASE_END_3H}
        unit="mg/dL"
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    const chart = GlucoseChartObject.find(locator, { name: CHART_LABEL });
    await chart.expectAccessible();
    await chart.expectPlot();
    await chart.expandTreatments(TREATMENTS_TABLE_LABEL);

    const table = chart.treatmentsTable(TREATMENTS_TABLE_LABEL);
    await table.expectAccessible();
    await table.expectCellText(
      't-long',
      'notes',
      'Longer note describing a meal, an outdoor walk, and a minor infusion set adjustment that should wrap neatly inside the table cell without causing horizontal page overflow on narrow screens.',
    );

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('table-expanded: expands readings table accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseChart
        readings={DEFAULT_3H_READINGS}
        start={BASE_START}
        end={BASE_END_3H}
        unit="mg/dL"
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    const chart = GlucoseChartObject.find(locator, { name: CHART_LABEL });
    await chart.expectAccessible();
    await chart.expectPlot();
    await chart.expandReadings(READINGS_TABLE_LABEL);

    const table = chart.readingsTable(READINGS_TABLE_LABEL);
    await table.expectAccessible();
    await table.expectRowCount(36);

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('keyboard: Tab reaches readings disclosure, Enter expands, Space collapses', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseChart
        readings={DEFAULT_3H_READINGS}
        treatments={SAMPLE_TREATMENTS}
        start={BASE_START}
        end={BASE_END_3H}
        unit="mg/dL"
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    const chart = GlucoseChartObject.find(locator, { name: CHART_LABEL });
    const readingsDisclosure = chart.readingsDisclosure(READINGS_TABLE_LABEL);
    await readingsDisclosure.expectCollapsed();
    await chart.expectNoReadingsTable();

    await userEvent.tab();
    await readingsDisclosure.expectTriggerFocused();
    await readingsDisclosure.pressKey('Enter');
    await readingsDisclosure.expectExpanded();
    await chart.readingsTable(READINGS_TABLE_LABEL).expectAccessible();

    await readingsDisclosure.pressKey(' ');
    await readingsDisclosure.expectCollapsed();

    const treatmentsDisclosure = chart.treatmentsDisclosure(TREATMENTS_TABLE_LABEL);
    await userEvent.tab();
    await treatmentsDisclosure.expectTriggerFocused();
    await treatmentsDisclosure.pressKey('Enter');
    await treatmentsDisclosure.expectExpanded();
    await chart.treatmentsTable(TREATMENTS_TABLE_LABEL).expectAccessible();

    await treatmentsDisclosure.pressKey(' ');
    await treatmentsDisclosure.expectCollapsed();

    await expectNoAxeViolations(container);
  });

  test('24h expanded readings table has 1440 rows', async () => {
    const { locator } = await renderWithProviders(
      <GlucoseChart
        readings={RANGE_24H_READINGS}
        start={BASE_START}
        end={BASE_END_24H}
        unit="mg/dL"
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    const chart = GlucoseChartObject.find(locator, { name: CHART_LABEL });
    await chart.expectAccessible();
    await chart.expandReadings(READINGS_TABLE_LABEL);
    await chart.readingsTable(READINGS_TABLE_LABEL).expectRowCount(1440);
  });

  test('headingLevel={2}: both disclosure headings render at level 2', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseChart
        readings={DEFAULT_3H_READINGS}
        treatments={SAMPLE_TREATMENTS}
        start={BASE_START}
        end={BASE_END_3H}
        unit="mg/dL"
        headingLevel={2}
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    const chart = GlucoseChartObject.find(locator, { name: CHART_LABEL });
    await chart.expectReadingsDisclosure(READINGS_TABLE_LABEL, 2);
    await chart.expectTreatmentsDisclosure(TREATMENTS_TABLE_LABEL, 2);

    await expectNoAxeViolations(container);
  });

  test('re-rendering from mg/dL to mmol/L updates summary values and table cells', async () => {
    const screen = await renderWithProviders(
      <GlucoseChart
        readings={SINGLE_READING}
        start={BASE_START}
        end={BASE_END_3H}
        unit="mg/dL"
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    const chart = GlucoseChartObject.find(screen.locator, { name: CHART_LABEL });
    await chart.expandReadings(READINGS_TABLE_LABEL);
    await chart
      .lastValue(
        en('glucose.valueLabel', {
          value: '118',
          unit: en('glucose.unit.mgdl'),
          range: en('glucose.range.inRange'),
        }),
      )
      .expectAccessible();

    await screen.rerender(
      <GlucoseChart
        readings={SINGLE_READING}
        start={BASE_START}
        end={BASE_END_3H}
        unit="mmol/L"
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    await chart
      .lastValue(
        en('glucose.valueLabel', {
          value: '6.5',
          unit: en('glucose.unit.mmol'),
          range: en('glucose.range.inRange'),
        }),
      )
      .expectAccessible();
    await chart
      .readingsTable(READINGS_TABLE_LABEL)
      .expectCellText(
        'single-1',
        'glucose',
        `6.5${en('glucose.unit.mmol')}${en('glucose.range.inRange')}`,
      );
  });

  test('renders HTML-like treatment notes as literal text', async () => {
    const xssNote = '<b>bold</b> <script>alert(1)</script>';
    const { container, locator } = await renderWithProviders(
      <GlucoseChart
        readings={SINGLE_READING}
        treatments={[{ id: 't-xss', at: BASE_START + 60_000, notes: xssNote }]}
        start={BASE_START}
        end={BASE_END_3H}
        unit="mg/dL"
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    const chart = GlucoseChartObject.find(locator, { name: CHART_LABEL });
    await chart.expandTreatments(TREATMENTS_TABLE_LABEL);
    await chart.treatmentsTable(TREATMENTS_TABLE_LABEL).expectCellText('t-xss', 'notes', xssNote);

    await expectNoAxeViolations(container);
  });

  test('re-rendering with an appended reading updates last value and time without a live region', async () => {
    const firstReadingTime = BASE_START + 60 * 60_000;
    const secondReadingTime = BASE_START + 65 * 60_000;
    const screen = await renderWithProviders(
      <GlucoseChart
        readings={SINGLE_READING}
        start={BASE_START}
        end={BASE_END_3H}
        unit="mg/dL"
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    const chart = GlucoseChartObject.find(screen.locator, { name: CHART_LABEL });
    await chart.expectNoLiveRegion();
    await chart.expectLastTime(formatClock(firstReadingTime));

    await screen.rerender(
      <GlucoseChart
        readings={[
          ...SINGLE_READING,
          { id: 'single-2', at: secondReadingTime, mgdl: 142, type: 'sgv', direction: 'SingleUp' },
        ]}
        start={BASE_START}
        end={BASE_END_3H}
        unit="mg/dL"
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    await chart.expectLastTime(formatClock(secondReadingTime));
    await chart
      .lastValue(
        en('glucose.valueLabel', {
          value: '142',
          unit: en('glucose.unit.mgdl'),
          range: en('glucose.range.inRange'),
        }),
      )
      .expectAccessible();
    await chart.expectNoLiveRegion();
  });

  test('re-rendering from empty to data measures the plot container and draws the plot', async () => {
    const screen = await renderWithProviders(
      <GlucoseChart
        readings={[]}
        start={BASE_START}
        end={BASE_END_3H}
        unit="mg/dL"
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    const chart = GlucoseChartObject.find(screen.locator, { name: CHART_LABEL });
    await chart.expectEmpty();

    await screen.rerender(
      <GlucoseChart
        readings={DEFAULT_3H_READINGS}
        start={BASE_START}
        end={BASE_END_3H}
        unit="mg/dL"
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    await chart.expectPlot();
  });

  test('meter reading at 30 mg/dL shows 30 and urgent-low in the readings table, not sensor error', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseChart
        readings={[
          { id: 's-1', at: BASE_START + 10 * 60_000, mgdl: 120, type: 'sgv', direction: 'Flat' },
          { id: 'mbg-30', at: BASE_START + 20 * 60_000, mgdl: 30, type: 'mbg' },
        ]}
        start={BASE_START}
        end={BASE_END_3H}
        unit="mg/dL"
        label={CHART_LABEL}
        emptyState={sampleEmptyState()}
      />,
    );

    const chart = GlucoseChartObject.find(locator, { name: CHART_LABEL });
    await chart.expectAccessible();
    await chart.expectPlot();
    await chart.expandReadings(READINGS_TABLE_LABEL);

    const table = chart.readingsTable(READINGS_TABLE_LABEL);
    await table.expectAccessible();
    await table.expectCellText('mbg-30', 'source', en('glucoseChart.source.meter'));
    await table.expectCellText(
      'mbg-30',
      'glucose',
      `30${en('glucose.unit.mgdl')}${en('glucose.range.urgentLow')}`,
    );

    await expectNoAxeViolations(container);
  });

  // Forced-colours emulation does not apply under a dark colour scheme: run on light instances only.
  test.skipIf(window.matchMedia('(prefers-color-scheme: dark)').matches)(
    'forced-colors: renders default chart under forced-colors active emulation',
    async () => {
      await commands.setForcedColors('active');
      onTestFinished(async () => {
        await commands.setForcedColors('none');
      });

      const { container, locator } = await renderWithProviders(
        <GlucoseChart
          readings={DEFAULT_3H_READINGS}
          treatments={SAMPLE_TREATMENTS}
          start={BASE_START}
          end={BASE_END_3H}
          unit="mg/dL"
          label={CHART_LABEL}
          emptyState={sampleEmptyState()}
        />,
      );

      const chart = GlucoseChartObject.find(locator, { name: CHART_LABEL });
      await chart.expectAccessible();
      await chart.expectPlot();

      await expectNoAxeViolations(container);
      await screenshot();
    },
  );
});
