// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
import { EmptyState } from '../EmptyState/EmptyState';
import {
  BELOW_ABOVE_READINGS,
  DAY_READINGS,
  DAY_START,
  FIXTURE_END,
  GAP_READINGS,
  LONG_NOTE_TREATMENTS,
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

type ExampleProps = Omit<GlucoseChartProps, 'label' | 'emptyState' | 'unit'> &
  Partial<Pick<GlucoseChartProps, 'unit'>>;

function Example(props: ExampleProps) {
  const { t } = useTranslation();
  return (
    <GlucoseChart
      unit="mg/dL"
      {...props}
      label={t('catalog.sample.glucoseChartLabel')}
      emptyState={<EmptyState title={t('catalog.sample.glucoseChartEmpty')} />}
    />
  );
}

const day = { start: DAY_START, end: FIXTURE_END };
const threeHours = { start: THREE_HOURS_START, end: FIXTURE_END };

export default {
  name: 'GlucoseChart',
  states: [
    { id: 'default-mgdl', render: () => <Example readings={DAY_READINGS} {...day} /> },
    {
      id: 'default-mmol',
      render: () => <Example readings={DAY_READINGS} {...day} unit="mmol/L" />,
    },
    {
      id: 'two-weeks',
      render: () => (
        <Example readings={TWO_WEEKS_READINGS} start={TWO_WEEKS_START} end={FIXTURE_END} />
      ),
    },
    {
      id: 'one-minute-day',
      render: () => <Example readings={ONE_MINUTE_DAY_READINGS} {...day} />,
    },
    {
      id: 'zoomed-marks',
      render: () => <Example readings={THREE_HOURS_READINGS} {...threeHours} />,
    },
    {
      id: 'with-treatments',
      render: () => (
        <Example readings={THREE_HOURS_READINGS} treatments={TREATMENTS} {...threeHours} />
      ),
    },
    {
      id: 'custom-thresholds',
      render: () => (
        <Example
          readings={DAY_READINGS}
          {...day}
          thresholds={{ bgLow: 70, bgTargetBottom: 90, bgTargetTop: 160, bgHigh: 250 }}
        />
      ),
    },
    { id: 'gaps', render: () => <Example readings={GAP_READINGS} {...threeHours} /> },
    {
      id: 'sensor-errors',
      render: () => <Example readings={SENSOR_ERROR_READINGS} {...threeHours} />,
    },
    {
      id: 'below-above-range',
      render: () => <Example readings={BELOW_ABOVE_READINGS} {...threeHours} />,
    },
    { id: 'single-reading', render: () => <Example readings={SINGLE_READING} {...threeHours} /> },
    {
      id: 'stale',
      render: () => <Example readings={THREE_HOURS_READINGS} {...threeHours} isStale />,
    },
    {
      id: 'treatments-only',
      render: () => <Example readings={[]} treatments={TREATMENTS} {...threeHours} />,
    },
    { id: 'empty', render: () => <Example readings={[]} {...day} /> },
    {
      id: 'long-note',
      render: () => (
        <Example
          readings={THREE_HOURS_READINGS}
          treatments={LONG_NOTE_TREATMENTS}
          {...threeHours}
        />
      ),
    },
  ],
} satisfies CatalogEntry;
