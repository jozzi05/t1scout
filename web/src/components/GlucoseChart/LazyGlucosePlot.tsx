import { lazy, memo, Suspense } from 'react';
import { useTranslation } from 'react-i18next';

import { ChartBoundary } from '../Chart/ChartBoundary';
import { Text } from '../Text/Text';
import type { GlucosePlotProps } from './GlucosePlot';

const GlucosePlot = lazy(() => import('./GlucosePlot'));

export interface LazyGlucosePlotProps extends Omit<GlucosePlotProps, 'surfaceTestId'> {
  /** Size classes of the plot area (height and width come from the caller). */
  sizeClassName: string;
  'data-testid'?: string;
}

const unavailableClasses = 'flex items-center rounded-md border border-border p-4';

/**
 * The plot, loaded on first render in its own chunk (uPlot and its stylesheet). The plot area is
 * `aria-hidden`: the summary and the tables are the chart's accessible form. While loading it stays empty
 * (no live region for a decorative plot); if the chunk fails, a message replaces only the plot area.
 * Memoized: a drag re-renders the chart on every frame, and the plot draws itself (its props stay the same).
 */
export const LazyGlucosePlot = memo(function LazyGlucosePlot({
  sizeClassName,
  'data-testid': testId = 'glucose-chart-plot',
  ...props
}: LazyGlucosePlotProps) {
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
          {/* The surface exists once the chunk has loaded and the plot is set up. */}
          <GlucosePlot {...props} surfaceTestId={`${testId}-surface`} />
        </Suspense>
      </div>
    </ChartBoundary>
  );
});
