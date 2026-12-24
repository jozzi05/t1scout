import { lazy, Suspense } from 'react';
import { useTranslation } from 'react-i18next';

import { Text } from '../Text/Text';
import { ChartBoundary } from './ChartBoundary';
import type { EChartProps } from './EChart';

const EChart = lazy(() => import('./EChart'));

export interface LazyEChartProps extends EChartProps {
  /** Size classes of the plot area (height and width come from the caller). */
  sizeClassName: string;
  'data-testid'?: string;
}

const unavailableClasses = 'flex items-center rounded-md border border-border p-4';

/**
 * The chart, loaded on first render in its own chunk. The plot area is `aria-hidden`: a chart's text
 * summary and table are its accessible form. While loading it stays empty (no live region for a decorative
 * plot); if the chunk fails, a message replaces only the plot area.
 */
export function LazyEChart({
  sizeClassName,
  'data-testid': testId = 'chart',
  ...props
}: LazyEChartProps) {
  const { t } = useTranslation();
  return (
    <ChartBoundary
      fallback={
        <div
          data-testid={`${testId}-unavailable`}
          className={`${sizeClassName} ${unavailableClasses}`}
        >
          <Text variant="muted">{t('chart.unavailable')}</Text>
        </div>
      }
    >
      <div aria-hidden="true" data-testid={testId} className={sizeClassName}>
        <Suspense fallback={null}>
          {/* The surface exists once the chunk has loaded and the chart is set up. */}
          <EChart {...props} surfaceTestId={`${testId}-surface`} />
        </Suspense>
      </div>
    </ChartBoundary>
  );
}
