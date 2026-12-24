// The chart's code fails to load (a network error on the lazy chunk): only the plot area says so.
import { describe, test, vi } from 'vitest';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { EmptyState } from '../EmptyState/EmptyState';
import { DAY_READINGS, DAY_START, FIXTURE_END } from './fixtures';
import { GlucoseChart } from './GlucoseChart';
import { GlucoseChartObject } from './GlucoseChart.po';

vi.mock('../EChart/EChart', () => {
  throw new Error('Failed to fetch dynamically imported module');
});

const LABEL = 'Glucose over time';

describe('GlucoseChart without its chart code', () => {
  test('keeps the summary and tables and says the chart could not be loaded', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseChart
        readings={DAY_READINGS}
        start={DAY_START}
        end={FIXTURE_END}
        unit="mg/dL"
        label={LABEL}
        emptyState={<EmptyState title={en('glucoseChart.noReadingsInWindow')} />}
      />,
    );
    const glucoseChart = GlucoseChartObject.find(locator, { label: LABEL });
    await glucoseChart.expectUnavailable();
    await glucoseChart.expectReadingCount(en('glucoseChart.readingCount', { count: 288 }));
    await glucoseChart.readings().toggle();
    await glucoseChart.readingsTable().expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });
});
