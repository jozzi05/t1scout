import { memo } from 'react';
import { useTranslation } from 'react-i18next';

import type { GlucoseUnit, Thresholds } from '../../glucose/format';
import { GlucoseValue } from '../GlucoseValue/GlucoseValue';
import { RANGE_KEYS, RANGES, type TimeWindow } from './model';
import type { WindowSummary } from './summary';

const summaryClasses = 'grid grid-cols-1 gap-x-6 gap-y-2 sm:grid-cols-2';
const termClasses = 'text-sm text-muted';
const detailClasses = 'flex flex-wrap items-baseline gap-x-2 text-base text-on-surface';
const shareListClasses = 'flex flex-wrap gap-x-3 text-base text-on-surface';

export interface ChartSummaryProps {
  window: TimeWindow;
  summary: WindowSummary;
  unit: GlucoseUnit;
  thresholds: Thresholds;
  /** The last reading in the window is the newest one and it is stale. */
  lastIsStale: boolean;
  timeFormat: Intl.DateTimeFormat;
  percent: Intl.NumberFormat;
  locale: string;
}

/**
 * The visible window in words: the chart's caption. Memoized so it renders only when its (deferred) window
 * changes, not on every frame of a drag.
 */
export const ChartSummary = memo(function ChartSummary({
  window,
  summary,
  unit,
  thresholds,
  lastIsStale,
  timeFormat,
  percent,
  locale,
}: ChartSummaryProps) {
  const { t } = useTranslation();
  return (
    <figcaption>
      <dl data-testid="glucose-chart-summary" className={summaryClasses}>
        <div>
          <dt className={termClasses}>{t('glucoseChart.timeRange')}</dt>
          <dd data-testid="glucose-chart-time-range" className={detailClasses}>
            {timeFormat.formatRange(window.start, window.end)}
          </dd>
        </div>
        <div>
          <dt className={termClasses}>{t('glucoseChart.readings')}</dt>
          <dd data-testid="glucose-chart-reading-count" className={detailClasses}>
            {summary.readingCount > 0
              ? t('glucoseChart.readingCount', { count: summary.readingCount })
              : t('glucoseChart.noSensorReadings')}
          </dd>
        </div>
        {summary.last && (
          <div>
            <dt className={termClasses}>{t('glucoseChart.lastReading')}</dt>
            <dd className={detailClasses}>
              <GlucoseValue
                mgdl={summary.last.mgdl}
                unit={unit}
                thresholds={thresholds}
                isStale={lastIsStale}
                data-testid="glucose-chart-last"
              />
              <span data-testid="glucose-chart-last-time">
                {t('glucoseChart.atTime', { time: timeFormat.format(summary.last.at) })}
              </span>
            </dd>
          </div>
        )}
        {summary.lowest && (
          <div>
            <dt className={termClasses}>{t('glucoseChart.lowest')}</dt>
            <dd className={detailClasses}>
              <GlucoseValue
                mgdl={summary.lowest.mgdl}
                unit={unit}
                thresholds={thresholds}
                data-testid="glucose-chart-lowest"
              />
            </dd>
          </div>
        )}
        {summary.highest && (
          <div>
            <dt className={termClasses}>{t('glucoseChart.highest')}</dt>
            <dd className={detailClasses}>
              <GlucoseValue
                mgdl={summary.highest.mgdl}
                unit={unit}
                thresholds={thresholds}
                data-testid="glucose-chart-highest"
              />
            </dd>
          </div>
        )}
        {summary.readingCount > 0 && (
          <div>
            <dt className={termClasses}>{t('glucoseChart.timeInRange')}</dt>
            <dd>
              <ul data-testid="glucose-chart-time-in-range" className={shareListClasses}>
                {RANGES.map((range) => (
                  <li key={range} data-testid={`glucose-chart-share-${range}`}>
                    {t('glucoseChart.rangeShare', {
                      range: t(`glucose.range.${RANGE_KEYS[range]}`),
                      percent: percent.format(summary.rangeCounts[range] / summary.readingCount),
                    })}
                  </li>
                ))}
              </ul>
            </dd>
          </div>
        )}
        {summary.sensorErrorCount > 0 && (
          <div>
            <dt className={termClasses}>{t('glucoseChart.sensorErrors')}</dt>
            <dd data-testid="glucose-chart-sensor-errors" className={detailClasses}>
              {new Intl.NumberFormat(locale).format(summary.sensorErrorCount)}
            </dd>
          </div>
        )}
      </dl>
    </figcaption>
  );
});
