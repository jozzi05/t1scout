// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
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
import { GlucoseChart, type GlucoseChartProps } from './GlucoseChart';

function ChartSample(props: Omit<GlucoseChartProps, 'emptyState' | 'label'>) {
  const { t } = useTranslation();
  return (
    <GlucoseChart
      {...props}
      label={t('glucoseChart.readings')}
      emptyState={
        <EmptyState title={t('catalog.sample.emptyStateTitle')}>
          {t('catalog.sample.emptyStateBody')}
        </EmptyState>
      }
    />
  );
}

export default {
  name: 'GlucoseChart',
  states: [
    {
      id: 'default-mgdl',
      render: () => (
        <ChartSample
          readings={DEFAULT_3H_READINGS}
          start={BASE_START}
          end={BASE_END_3H}
          unit="mg/dL"
        />
      ),
    },
    {
      id: 'default-mmol',
      render: () => (
        <ChartSample
          readings={DEFAULT_3H_READINGS}
          start={BASE_START}
          end={BASE_END_3H}
          unit="mmol/L"
        />
      ),
    },
    {
      id: 'range-2h',
      render: () => (
        <ChartSample
          readings={RANGE_2H_READINGS}
          start={BASE_START}
          end={BASE_END_2H}
          unit="mg/dL"
        />
      ),
    },
    {
      id: 'range-6h',
      render: () => (
        <ChartSample
          readings={RANGE_6H_READINGS}
          start={BASE_START}
          end={BASE_END_6H}
          unit="mg/dL"
        />
      ),
    },
    {
      id: 'range-12h',
      render: () => (
        <ChartSample
          readings={RANGE_12H_READINGS}
          start={BASE_START}
          end={BASE_END_12H}
          unit="mg/dL"
        />
      ),
    },
    {
      id: 'range-24h',
      render: () => (
        <ChartSample
          readings={RANGE_24H_READINGS}
          start={BASE_START}
          end={BASE_END_24H}
          unit="mg/dL"
        />
      ),
    },
    {
      id: 'with-treatments',
      render: () => (
        <ChartSample
          readings={DEFAULT_3H_READINGS}
          treatments={SAMPLE_TREATMENTS}
          start={BASE_START}
          end={BASE_END_3H}
          unit="mg/dL"
        />
      ),
    },
    {
      id: 'meal-bolus',
      render: () => (
        <ChartSample
          readings={DEFAULT_3H_READINGS}
          treatments={MEAL_BOLUS_TREATMENTS}
          start={BASE_START}
          end={BASE_END_3H}
          unit="mg/dL"
        />
      ),
    },
    {
      id: 'with-mbg',
      render: () => (
        <ChartSample
          readings={WITH_MBG_READINGS}
          start={BASE_START}
          end={BASE_END_3H}
          unit="mg/dL"
        />
      ),
    },
    {
      id: 'custom-thresholds',
      render: () => (
        <ChartSample
          readings={DEFAULT_3H_READINGS}
          start={BASE_START}
          end={BASE_END_3H}
          unit="mg/dL"
          thresholds={{ bgLow: 70, bgTargetBottom: 90, bgTargetTop: 160, bgHigh: 250 }}
        />
      ),
    },
    {
      id: 'gaps',
      render: () => (
        <ChartSample readings={GAPS_READINGS} start={BASE_START} end={BASE_END_3H} unit="mg/dL" />
      ),
    },
    {
      id: 'sensor-errors',
      render: () => (
        <ChartSample
          readings={SENSOR_ERRORS_READINGS}
          start={BASE_START}
          end={BASE_END_3H}
          unit="mg/dL"
        />
      ),
    },
    {
      id: 'below-above-range',
      render: () => (
        <ChartSample
          readings={BELOW_ABOVE_READINGS}
          start={BASE_START}
          end={BASE_END_3H}
          unit="mg/dL"
        />
      ),
    },
    {
      id: 'single-reading',
      render: () => (
        <ChartSample readings={SINGLE_READING} start={BASE_START} end={BASE_END_3H} unit="mg/dL" />
      ),
    },
    {
      id: 'empty',
      render: () => <ChartSample readings={[]} start={BASE_START} end={BASE_END_3H} unit="mg/dL" />,
    },
    {
      id: 'treatments-only',
      render: () => (
        <ChartSample
          readings={[]}
          treatments={SAMPLE_TREATMENTS}
          start={BASE_START}
          end={BASE_END_3H}
          unit="mg/dL"
        />
      ),
    },
    {
      id: 'stale',
      render: () => (
        <ChartSample
          readings={DEFAULT_3H_READINGS}
          start={BASE_START}
          end={BASE_END_3H}
          unit="mg/dL"
          isStale
        />
      ),
    },
    {
      id: 'long-note',
      render: () => (
        <ChartSample
          readings={DEFAULT_3H_READINGS}
          treatments={LONG_NOTE_TREATMENTS}
          start={BASE_START}
          end={BASE_END_3H}
          unit="mg/dL"
        />
      ),
    },
    {
      id: 'table-expanded',
      render: () => (
        <ChartSample
          readings={DEFAULT_3H_READINGS}
          start={BASE_START}
          end={BASE_END_3H}
          unit="mg/dL"
        />
      ),
    },
  ],
} satisfies CatalogEntry;
