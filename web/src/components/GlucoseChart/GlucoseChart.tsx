import { Fragment, useEffect, useMemo, useState, type ReactNode } from 'react';
import { useTranslation } from 'react-i18next';

import { DEFAULT_THRESHOLDS, type GlucoseUnit, type Thresholds } from '../../glucose/format';
import { Disclosure, type DisclosureHeadingLevel } from '../Disclosure/Disclosure';
import { GlucoseValue } from '../GlucoseValue/GlucoseValue';
import { RangeMark } from '../Marks/RangeMark';
import { Table, type TableColumn } from '../Table/Table';
import { TrendArrow } from '../TrendArrow/TrendArrow';
import {
  buildLayout,
  hasTreatmentContent,
  isChartEmpty,
  isInRange,
  type ChartReading,
  type ChartTreatment,
} from './layout';
import {
  AboveRangeCaret,
  BelowRangeCaret,
  CarbsMark,
  InsulinMark,
  MeterMark,
  NoteMark,
} from './marks';
import { buildSummary, endpointToMgdl, spansMultipleLocalDays } from './summary';
import { Trace } from './Trace';

export type { ChartReading, ChartTreatment };

export interface GlucoseChartProps {
  readings: readonly ChartReading[];
  treatments?: readonly ChartTreatment[];
  /** Inclusive start, exclusive end, epoch ms. Caller owns the range. */
  start: number;
  end: number;
  /** Required. Never defaulted. */
  unit: GlucoseUnit;
  /** mg/dL, Nightscout names. Defaults to `DEFAULT_THRESHOLDS`. */
  thresholds?: Thresholds;
  /** Caller decides, as on `GlucoseValue`. Applies to the last SGV. */
  isStale?: boolean;
  /** Required. Shown when nothing lies in `[start, end)` or `end <= start`. */
  emptyState: ReactNode;
  /** Accessible name of the figure, translated by the caller. */
  label: string;
  /** Passed to both disclosures. Default 3. */
  headingLevel?: DisclosureHeadingLevel;
  'data-testid'?: string;
}

interface ContainerSize {
  width: number;
  height: number;
  fontSize: number;
}

const ZERO_SIZE: ContainerSize = { width: 0, height: 0, fontSize: 16 };

function useContainerSize(element: HTMLDivElement | null): ContainerSize {
  const [size, setSize] = useState<ContainerSize>(ZERO_SIZE);

  useEffect(() => {
    if (element === null) {
      return;
    }

    const update = (nextWidth: number, nextHeight: number) => {
      const width = Math.round(nextWidth);
      const height = Math.round(nextHeight);
      const fontSize = Number.parseFloat(getComputedStyle(document.documentElement).fontSize) || 16;
      setSize((prev) => {
        if (prev.width === width && prev.height === height && prev.fontSize === fontSize) {
          return prev;
        }
        return { width, height, fontSize };
      });
    };

    const rect = element.getBoundingClientRect();
    update(rect.width, rect.height);

    const observer = new ResizeObserver((entries) => {
      const entry = entries[0];
      if (entry === undefined) {
        return;
      }
      update(entry.contentRect.width, entry.contentRect.height);
    });

    observer.observe(element);
    return () => {
      observer.disconnect();
    };
  }, [element]);

  return size;
}

const rootClasses = 'flex flex-col gap-4 rounded-md bg-surface-raised p-4 text-on-surface';
const summaryClasses = 'text-sm text-on-surface';
const dlClasses = 'flex flex-wrap gap-x-6 gap-y-3';
const itemClasses = 'flex flex-col gap-0.5';
const dtClasses = 'text-sm font-medium text-muted';
const ddClasses = 'flex flex-wrap items-baseline gap-2 text-base font-medium text-on-surface';
const plotContainerClasses = 'h-64 w-full md:h-80';
const plotSvgClasses = 'block size-full';
const axisLineClasses = 'stroke-border';
const axisTextClasses = 'fill-muted text-sm';
const meterMarkClasses = 'text-on-surface';
const meterBelowCaretClasses = 'text-glucose-urgent-low';
const meterAboveCaretClasses = 'text-glucose-urgent-high';
const carbsMarkClasses = 'text-accent';
const insulinMarkClasses = 'text-primary';
const noteMarkClasses = 'text-on-surface';
const legendClasses = 'flex flex-wrap items-center gap-x-4 gap-y-2 text-sm text-on-surface';
const legendItemClasses = 'inline-flex items-center gap-1.5';
const legendUrgentLowClasses = 'inline-block size-4 shrink-0 self-center text-glucose-urgent-low';
const legendLowClasses = 'inline-block size-4 shrink-0 self-center text-glucose-low';
const legendInRangeClasses = 'inline-block size-4 shrink-0 self-center text-glucose-in-range';
const legendHighClasses = 'inline-block size-4 shrink-0 self-center text-glucose-high';
const legendUrgentHighClasses = 'inline-block size-4 shrink-0 self-center text-glucose-urgent-high';
const legendMeterClasses = 'inline-block size-4 shrink-0 self-center text-on-surface';
const legendCarbsClasses = 'inline-block size-4 shrink-0 self-center text-accent';
const legendInsulinClasses = 'inline-block size-4 shrink-0 self-center text-primary';
const legendNoteClasses = 'inline-block size-4 shrink-0 self-center text-on-surface';
const emptyDashClasses = 'text-muted';
const disclosuresClasses = 'flex flex-col gap-2 border-t border-border pt-2';

const EMPTY_TREATMENTS: readonly ChartTreatment[] = [];

function formatTime(at: number, locale: string, includeDate: boolean): string {
  return new Intl.DateTimeFormat(
    locale,
    includeDate
      ? { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' }
      : { hour: 'numeric', minute: '2-digit' },
  ).format(new Date(at));
}

function formatRange(start: number, end: number, locale: string, multiDay: boolean): string {
  const formatter = new Intl.DateTimeFormat(
    locale,
    multiDay
      ? { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' }
      : { hour: 'numeric', minute: '2-digit' },
  );
  return formatter.formatRange(new Date(start), new Date(end));
}

function formatTreatmentAmount(
  treatment: ChartTreatment,
  locale: string,
  carbsUnit: string,
  insulinUnit: string,
): string {
  const parts: string[] = [];
  const numberFormat = new Intl.NumberFormat(locale, { maximumFractionDigits: 2 });
  if (treatment.carbs !== undefined && treatment.carbs > 0) {
    parts.push(`${numberFormat.format(treatment.carbs)} ${carbsUnit}`);
  }
  if (treatment.insulin !== undefined && treatment.insulin > 0) {
    parts.push(`${numberFormat.format(treatment.insulin)} ${insulinUnit}`);
  }
  return parts.join(', ');
}

/**
 * Glucose chart catalog component: hand-written SVG plot (`aria-hidden`) paired with a visible
 * `<figcaption>` summary list, legend, and collapsible readings/treatments tables that mount only
 * while expanded. Summary statistics cover SGV readings only; MBG meter readings are counted
 * separately and shown with their source in the readings table.
 */
export function GlucoseChart({
  readings,
  treatments = EMPTY_TREATMENTS,
  start,
  end,
  unit,
  thresholds = DEFAULT_THRESHOLDS,
  isStale = false,
  emptyState,
  label,
  headingLevel = 3,
  'data-testid': testId = 'glucose-chart',
}: GlucoseChartProps) {
  const { t, i18n } = useTranslation();
  const locale = i18n.resolvedLanguage ?? i18n.language;
  const [plotContainer, setPlotContainer] = useState<HTMLDivElement | null>(null);
  const measured = useContainerSize(plotContainer);
  const [readingsExpanded, setReadingsExpanded] = useState(false);
  const [treatmentsExpanded, setTreatmentsExpanded] = useState(false);

  const empty = useMemo(
    () => isChartEmpty(readings, treatments, start, end),
    [readings, treatments, start, end],
  );

  const multiDay = useMemo(() => spansMultipleLocalDays(start, end), [start, end]);

  const summary = useMemo(
    () => buildSummary(readings, start, end, unit, locale),
    [readings, start, end, unit, locale],
  );

  const layout = useMemo(
    () =>
      buildLayout({
        readings,
        treatments,
        start,
        end,
        unit,
        thresholds,
        width: measured.width,
        height: measured.height,
        locale,
        rootFontSize: measured.fontSize,
      }),
    [readings, treatments, start, end, unit, thresholds, measured, locale],
  );

  const inRangeReadings = useMemo(
    () =>
      readings
        .filter((r) => isInRange(r.at, start, end))
        .slice()
        .sort((a, b) => b.at - a.at),
    [readings, start, end],
  );

  const inRangeTreatments = useMemo(
    () =>
      treatments
        .filter((tr) => isInRange(tr.at, start, end) && hasTreatmentContent(tr))
        .slice()
        .sort((a, b) => b.at - a.at),
    [treatments, start, end],
  );

  const unitLabel = unit === 'mmol/L' ? t('glucose.unit.mmol') : t('glucose.unit.mgdl');

  const readingColumns = useMemo<readonly TableColumn<ChartReading>[]>(
    () => [
      {
        id: 'time',
        label: t('glucoseChart.column.time'),
        cell: (item) => formatTime(item.at, locale, multiDay),
      },
      {
        id: 'source',
        label: t('glucoseChart.column.source'),
        cell: (item) =>
          item.type === 'mbg' ? t('glucoseChart.source.meter') : t('glucoseChart.source.sensor'),
      },
      {
        id: 'glucose',
        label: t('glucoseChart.column.glucose'),
        align: 'end',
        cell: (item) => (
          <GlucoseValue
            mgdl={item.mgdl}
            unit={unit}
            source={item.type === 'mbg' ? 'meter' : 'sensor'}
            thresholds={thresholds}
            data-testid={`${testId}-reading-value-${item.id}`}
          />
        ),
      },
      {
        id: 'trend',
        label: t('glucoseChart.column.trend'),
        cell: (item) =>
          item.direction !== undefined && item.direction !== null ? (
            <TrendArrow
              direction={item.direction}
              data-testid={`${testId}-reading-trend-${item.id}`}
            />
          ) : (
            <span className={emptyDashClasses}>{t('glucose.noReading')}</span>
          ),
      },
    ],
    [t, locale, multiDay, unit, thresholds, testId],
  );

  const treatmentColumns = useMemo<readonly TableColumn<ChartTreatment>[]>(
    () => [
      {
        id: 'time',
        label: t('glucoseChart.column.time'),
        cell: (item) => formatTime(item.at, locale, multiDay),
      },
      {
        id: 'amount',
        label: t('glucoseChart.column.amount'),
        cell: (item) => {
          const amount = formatTreatmentAmount(item, locale, t('unit.carbs'), t('unit.insulin'));
          return amount.length > 0 ? (
            <span>{amount}</span>
          ) : (
            <span className={emptyDashClasses}>{t('glucose.noReading')}</span>
          );
        },
      },
      {
        id: 'notes',
        label: t('glucoseChart.column.notes'),
        cell: (item) =>
          item.notes !== undefined && item.notes.trim().length > 0 ? (
            <span>{item.notes}</span>
          ) : (
            <span className={emptyDashClasses}>{t('glucose.noReading')}</span>
          ),
      },
    ],
    [t, locale, multiDay],
  );

  if (empty) {
    return (
      <figure data-testid={testId} aria-label={label}>
        {emptyState}
      </figure>
    );
  }

  const markerY = layout.treatmentLaneY;
  const meterPx = 0.875 * measured.fontSize;
  const meterCaretPx = measured.fontSize;
  const carbsPx = 0.875 * measured.fontSize;
  const insulinPx = 0.875 * measured.fontSize;
  const notePx = 0.875 * measured.fontSize;

  return (
    <figure data-testid={testId} aria-label={label} className={rootClasses}>
      <figcaption data-testid={`${testId}-summary`} className={summaryClasses}>
        <dl className={dlClasses}>
          <div className={itemClasses} data-testid={`${testId}-summary-range`}>
            <dt className={dtClasses}>{t('glucoseChart.range')}</dt>
            <dd className={ddClasses}>{formatRange(start, end, locale, multiDay)}</dd>
          </div>

          {summary.hasSensorReadings ? (
            <>
              <div className={itemClasses} data-testid={`${testId}-summary-count`}>
                <dt className={dtClasses}>{t('glucoseChart.readings')}</dt>
                <dd className={ddClasses}>
                  {t('glucoseChart.readingCount', { count: summary.readingCount })}
                </dd>
              </div>
              {summary.last !== null && summary.lastAt !== null && (
                <div className={itemClasses} data-testid={`${testId}-summary-last`}>
                  <dt className={dtClasses}>{t('glucoseChart.lastReading')}</dt>
                  <dd className={ddClasses}>
                    <span data-testid={`${testId}-last-time`}>
                      {formatTime(summary.lastAt, locale, multiDay)}
                    </span>
                    <GlucoseValue
                      mgdl={endpointToMgdl(summary.last)}
                      unit={unit}
                      thresholds={thresholds}
                      isStale={isStale}
                      data-testid={`${testId}-last-value`}
                    />
                  </dd>
                </div>
              )}
              {summary.first !== null && (
                <div className={itemClasses} data-testid={`${testId}-summary-first`}>
                  <dt className={dtClasses}>{t('glucoseChart.first')}</dt>
                  <dd className={ddClasses}>
                    <GlucoseValue
                      mgdl={endpointToMgdl(summary.first)}
                      unit={unit}
                      thresholds={thresholds}
                      data-testid={`${testId}-first-value`}
                    />
                  </dd>
                </div>
              )}
              {summary.lowest !== null && (
                <div className={itemClasses} data-testid={`${testId}-summary-lowest`}>
                  <dt className={dtClasses}>{t('glucoseChart.lowest')}</dt>
                  <dd className={ddClasses}>
                    <GlucoseValue
                      mgdl={endpointToMgdl(summary.lowest)}
                      unit={unit}
                      thresholds={thresholds}
                      data-testid={`${testId}-lowest-value`}
                    />
                  </dd>
                </div>
              )}
              {summary.highest !== null && (
                <div className={itemClasses} data-testid={`${testId}-summary-highest`}>
                  <dt className={dtClasses}>{t('glucoseChart.highest')}</dt>
                  <dd className={ddClasses}>
                    <GlucoseValue
                      mgdl={endpointToMgdl(summary.highest)}
                      unit={unit}
                      thresholds={thresholds}
                      data-testid={`${testId}-highest-value`}
                    />
                  </dd>
                </div>
              )}
            </>
          ) : (
            <div className={itemClasses} data-testid={`${testId}-summary-no-sensor`}>
              <dt className={dtClasses}>{t('glucoseChart.readings')}</dt>
              <dd className={ddClasses}>{t('glucoseChart.noSensorReadings')}</dd>
            </div>
          )}

          {summary.sensorErrorCount > 0 && (
            <div className={itemClasses} data-testid={`${testId}-summary-errors`}>
              <dt className={dtClasses}>{t('glucoseChart.sensorErrors')}</dt>
              <dd className={ddClasses}>
                {t('glucoseChart.sensorErrorCount', { count: summary.sensorErrorCount })}
              </dd>
            </div>
          )}

          {summary.meterCount > 0 && (
            <div className={itemClasses} data-testid={`${testId}-summary-meter`}>
              <dt className={dtClasses}>{t('glucoseChart.meterReadings')}</dt>
              <dd className={ddClasses}>
                {t('glucoseChart.meterReadingCount', { count: summary.meterCount })}
              </dd>
            </div>
          )}
        </dl>
      </figcaption>

      <div ref={setPlotContainer} className={plotContainerClasses}>
        {measured.width > 0 && measured.height > 0 && (
          <svg
            data-testid={`${testId}-plot`}
            data-glucose-plot=""
            viewBox={`0 0 ${String(measured.width)} ${String(measured.height)}`}
            aria-hidden="true"
            focusable="false"
            className={plotSvgClasses}
          >
            {/* Y axis unit title */}
            <text
              x={layout.plotLeft}
              y={Math.round(measured.fontSize * 0.85)}
              className={axisTextClasses}
            >
              {unitLabel}
            </text>

            {/* Threshold lines */}
            {layout.thresholds.map((line) => (
              <line
                key={line.key}
                x1={layout.plotLeft}
                x2={layout.plotLeft + layout.plotWidth}
                y1={line.y}
                y2={line.y}
                className={axisLineClasses}
                strokeWidth={1}
                strokeDasharray={line.dashed ? '4 4' : undefined}
              />
            ))}

            {/* X axis baseline */}
            <line
              x1={layout.plotLeft}
              x2={layout.plotLeft + layout.plotWidth}
              y1={layout.plotTop + layout.plotHeight}
              y2={layout.plotTop + layout.plotHeight}
              className={axisLineClasses}
              strokeWidth={1}
            />

            {/* Y axis tick labels */}
            {layout.yTicks.map((tick) => (
              <text
                key={`${String(tick.mgdl)}-${tick.isThreshold ? 't' : 'd'}`}
                x={layout.plotLeft - 8}
                y={tick.labelY}
                textAnchor="end"
                dominantBaseline="middle"
                className={axisTextClasses}
              >
                {tick.label}
              </text>
            ))}

            {/* X axis tick labels */}
            {layout.xTicks.map((tick) => (
              <text
                key={tick.at}
                x={tick.x}
                y={layout.plotTop + layout.plotHeight + Math.round(measured.fontSize * 1.25)}
                textAnchor="middle"
                className={axisTextClasses}
              >
                {tick.label}
              </text>
            ))}

            {/* SGV trace */}
            <Trace points={layout.sgvPoints} isStale={isStale} rootFontSize={measured.fontSize} />

            {/* MBG meter markers */}
            {layout.mbgPoints.map((point) => (
              <Fragment key={point.id}>
                <MeterMark
                  x={point.x - meterPx / 2}
                  y={point.y - meterPx / 2}
                  width={meterPx}
                  height={meterPx}
                  className={meterMarkClasses}
                />
                {point.edge === 'below' && (
                  <BelowRangeCaret
                    x={point.x - meterCaretPx / 2}
                    y={point.y + meterPx * 0.2}
                    width={meterCaretPx}
                    height={meterCaretPx}
                    className={meterBelowCaretClasses}
                  />
                )}
                {point.edge === 'above' && (
                  <AboveRangeCaret
                    x={point.x - meterCaretPx / 2}
                    y={point.y - meterPx * 0.2 - meterCaretPx}
                    width={meterCaretPx}
                    height={meterCaretPx}
                    className={meterAboveCaretClasses}
                  />
                )}
              </Fragment>
            ))}

            {/* Treatment markers in their dedicated lane below the X axis */}
            {layout.treatmentMarkers.map((marker) => {
              if (marker.kind === 'carbs') {
                return (
                  <CarbsMark
                    key={marker.id}
                    x={marker.x - carbsPx / 2}
                    y={markerY - carbsPx / 2}
                    width={carbsPx}
                    height={carbsPx}
                    className={carbsMarkClasses}
                  />
                );
              }
              if (marker.kind === 'insulin') {
                return (
                  <InsulinMark
                    key={marker.id}
                    x={marker.x - insulinPx / 2}
                    y={markerY - insulinPx / 2}
                    width={insulinPx}
                    height={insulinPx}
                    className={insulinMarkClasses}
                  />
                );
              }
              return (
                <NoteMark
                  key={marker.id}
                  x={marker.x - notePx / 2}
                  y={markerY - notePx / 2}
                  width={notePx}
                  height={notePx}
                  className={noteMarkClasses}
                />
              );
            })}
          </svg>
        )}
      </div>

      <ul
        data-testid={`${testId}-legend`}
        data-glucose-legend=""
        aria-label={t('glucoseChart.legend')}
        className={legendClasses}
      >
        <li className={legendItemClasses}>
          <RangeMark range="urgent-low" className={legendUrgentLowClasses} />
          <span>{t('glucose.range.urgentLow')}</span>
        </li>
        <li className={legendItemClasses}>
          <RangeMark range="low" className={legendLowClasses} />
          <span>{t('glucose.range.low')}</span>
        </li>
        <li className={legendItemClasses}>
          <RangeMark range="in-range" className={legendInRangeClasses} />
          <span>{t('glucose.range.inRange')}</span>
        </li>
        <li className={legendItemClasses}>
          <RangeMark range="high" className={legendHighClasses} />
          <span>{t('glucose.range.high')}</span>
        </li>
        <li className={legendItemClasses}>
          <RangeMark range="urgent-high" className={legendUrgentHighClasses} />
          <span>{t('glucose.range.urgentHigh')}</span>
        </li>
        <li className={legendItemClasses}>
          <BelowRangeCaret className={legendUrgentLowClasses} />
          <span>{t('glucose.belowRangeLabel')}</span>
        </li>
        <li className={legendItemClasses}>
          <AboveRangeCaret className={legendUrgentHighClasses} />
          <span>{t('glucose.aboveRangeLabel')}</span>
        </li>
        <li className={legendItemClasses}>
          <MeterMark className={legendMeterClasses} />
          <span>{t('glucoseChart.marker.meter')}</span>
        </li>
        <li className={legendItemClasses}>
          <CarbsMark className={legendCarbsClasses} />
          <span>{t('glucoseChart.marker.carbs')}</span>
        </li>
        <li className={legendItemClasses}>
          <InsulinMark className={legendInsulinClasses} />
          <span>{t('glucoseChart.marker.insulin')}</span>
        </li>
        <li className={legendItemClasses}>
          <NoteMark className={legendNoteClasses} />
          <span>{t('glucoseChart.marker.note')}</span>
        </li>
      </ul>

      <div className={disclosuresClasses}>
        {inRangeReadings.length > 0 && (
          <Disclosure
            data-testid={`${testId}-readings`}
            title={t('glucoseChart.readingsTable')}
            headingLevel={headingLevel}
            isExpanded={readingsExpanded}
            onExpandedChange={setReadingsExpanded}
          >
            {readingsExpanded && (
              <Table
                data-testid={`${testId}-readings-table`}
                aria-label={t('glucoseChart.readingsTable')}
                columns={readingColumns}
                items={inRangeReadings}
                emptyState={emptyState}
              />
            )}
          </Disclosure>
        )}

        {inRangeTreatments.length > 0 && (
          <Disclosure
            data-testid={`${testId}-treatments`}
            title={t('glucoseChart.treatmentsTable')}
            headingLevel={headingLevel}
            isExpanded={treatmentsExpanded}
            onExpandedChange={setTreatmentsExpanded}
          >
            {treatmentsExpanded && (
              <Table
                data-testid={`${testId}-treatments-table`}
                aria-label={t('glucoseChart.treatmentsTable')}
                columns={treatmentColumns}
                items={inRangeTreatments}
                emptyState={emptyState}
              />
            )}
          </Disclosure>
        )}
      </div>
    </figure>
  );
}
