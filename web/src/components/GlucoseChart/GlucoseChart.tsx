import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from 'react';
import { useTranslation } from 'react-i18next';

import {
  DEFAULT_THRESHOLDS,
  type GlucoseRange,
  type GlucoseUnit,
  type Thresholds,
} from '../../glucose/format';
import { Button } from '../Button/Button';
import { Disclosure, type DisclosureHeadingLevel } from '../Disclosure/Disclosure';
import { LazyEChart } from '../EChart/LazyEChart';
import type { ChartTheme } from '../EChart/theme';
import type { ChartApi } from '../EChart/types';
import { EmptyState } from '../EmptyState/EmptyState';
import { GlucoseValue } from '../GlucoseValue/GlucoseValue';
import { RANGE_MARK_PATHS, TREATMENT_MARK_PATHS, TREATMENT_MARKS } from '../Marks/glucoseMarkPaths';
import { PathMark } from '../Marks/PathMark';
import { Table, type TableColumn } from '../Table/Table';
import { TrendArrow } from '../TrendArrow/TrendArrow';
import {
  availablePresets,
  carryWindow,
  countInWindow,
  DAY_MS,
  gapLimit,
  isInWindow,
  lineData,
  plotPoints,
  presetSpan,
  rangeRuns,
  shiftWindow,
  showsMarks,
  sortedInWindow,
  windowEndingAt,
  windowFromZoom,
  windowLimits,
  zoomWindow,
  type ChartReading,
  type ChartTreatment,
  type PresetId,
  type TimeWindow,
  type ZoomPayload,
} from './model';
import {
  buildGlucoseOption,
  marksUpdate,
  PLOT_INSET_X,
  type ChartText,
  type GlucoseOptionInput,
} from './option';
import { spansDays, summarize } from './summary';

export type { ChartReading, ChartTreatment } from './model';

export interface GlucoseChartProps {
  /** Sensor (SGV) readings, any order. */
  readings: readonly ChartReading[];
  treatments?: readonly ChartTreatment[];
  /** Loaded range `[start, end)`, epoch ms. The caller owns it. */
  start: number;
  end: number;
  /** First window shown, ending at `end` (ms). Defaults to 24 h, never more than the loaded range. */
  initialSpan?: number;
  /** Required, never defaulted. */
  unit: GlucoseUnit;
  /** mg/dL, Nightscout names. Defaults to `DEFAULT_THRESHOLDS`. */
  thresholds?: Thresholds;
  /** Caller decides; marks the newest reading when the window shows it. */
  isStale?: boolean;
  /** Shown instead of the chart when nothing lies in the loaded range (or `end <= start`). */
  emptyState: ReactNode;
  /** Accessible name of the figure, translated by the caller. */
  label: string;
  /** Level of the table headings. Default 3. */
  headingLevel?: DisclosureHeadingLevel;
  'data-testid'?: string;
}

const RANGES: readonly GlucoseRange[] = ['urgent-low', 'low', 'in-range', 'high', 'urgent-high'];

const figureClasses = 'flex min-w-0 flex-col gap-4';
const summaryClasses = 'grid grid-cols-1 gap-x-6 gap-y-2 sm:grid-cols-2';
const termClasses = 'text-sm text-muted';
const detailClasses = 'flex flex-wrap items-baseline gap-x-2 text-base text-on-surface';
const shareListClasses = 'flex flex-wrap gap-x-3 text-base text-on-surface';
const controlsClasses = 'flex flex-col gap-2 sm:flex-row sm:flex-wrap sm:gap-6';
const groupClasses = 'flex flex-wrap items-center gap-2';
const groupLabelClasses = 'w-full text-sm text-muted sm:w-auto';
const plotClassName = 'h-96 w-full';
const legendClasses = 'flex flex-wrap gap-x-4 gap-y-1 text-sm text-on-surface';
const legendItemClasses = 'inline-flex items-center gap-1';
const legendMarkClasses = 'inline-flex size-4 shrink-0';
const legendSvgClasses = 'size-4';
const noteCellClasses = 'max-w-prose break-words';

const rangeColorClasses: Record<GlucoseRange, string> = {
  'urgent-low': 'text-glucose-urgent-low',
  low: 'text-glucose-low',
  'in-range': 'text-glucose-in-range',
  high: 'text-glucose-high',
  'urgent-high': 'text-glucose-urgent-high',
};

const treatmentColorClasses = {
  carbs: 'text-accent',
  insulin: 'text-primary',
  note: 'text-on-surface',
} as const;

type RangeKey = 'urgentLow' | 'low' | 'inRange' | 'high' | 'urgentHigh';
const RANGE_KEYS: Record<GlucoseRange, RangeKey> = {
  'urgent-low': 'urgentLow',
  low: 'low',
  'in-range': 'inRange',
  high: 'high',
  'urgent-high': 'urgentHigh',
};

function sameWindow(a: TimeWindow, b: TimeWindow): boolean {
  return a.start === b.start && a.end === b.end;
}

/**
 * Glucose over time on Apache ECharts: zoom (wheel, pinch, buttons), pan (drag, buttons), presets, an
 * overview slider with a time-in-range strip, threshold band and limits, range shapes when zoomed in, and a
 * treatment lane. The canvas is `aria-hidden`; the summary of the visible window and the tables are its
 * accessible form. Live regions belong to the page.
 */
export function GlucoseChart({
  readings,
  treatments = [],
  start,
  end,
  initialSpan = DAY_MS,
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

  const loaded = useMemo(() => ({ start, end }), [start, end]);
  const sortedReadings = useMemo(() => sortedInWindow(readings, loaded), [readings, loaded]);
  const sortedTreatments = useMemo(
    () =>
      sortedInWindow(treatments, loaded).filter(
        (item) => item.carbs !== undefined || item.insulin !== undefined || Boolean(item.notes),
      ),
    [treatments, loaded],
  );
  const points = useMemo(
    () => plotPoints(sortedReadings, unit, thresholds),
    [sortedReadings, unit, thresholds],
  );
  const pointAts = useMemo(() => points.map((point) => point.at), [points]);

  // The visible window. A new initial span starts it over; a moved loaded range carries it along (a window
  // on the latest readings keeps following them), so live updates never undo the user's zoom.
  const initial = useMemo(() => windowEndingAt(initialSpan, loaded), [initialSpan, loaded]);
  const [viewState, setViewState] = useState({ initialSpan, loaded, view: initial });
  let view = viewState.view;
  if (viewState.initialSpan !== initialSpan) {
    view = initial;
    setViewState({ initialSpan, loaded, view });
  } else if (!sameWindow(viewState.loaded, loaded)) {
    view = carryWindow(viewState.view, viewState.loaded, loaded);
    setViewState({ initialSpan, loaded, view });
  }
  const viewRef = useRef(view);
  useLayoutEffect(() => {
    viewRef.current = view;
  }, [view]);

  const setView = useCallback((next: TimeWindow) => {
    setViewState((state) => (sameWindow(state.view, next) ? state : { ...state, view: next }));
  }, []);

  // Gesture and slider events arrive many times per frame: apply the last one per animation frame.
  const frame = useRef(0);
  useEffect(
    () => () => {
      cancelAnimationFrame(frame.current);
    },
    [],
  );
  const onDataZoom = useCallback(
    (payload: unknown) => {
      viewRef.current = windowFromZoom(payload as ZoomPayload, loaded, viewRef.current);
      if (frame.current === 0) {
        frame.current = requestAnimationFrame(() => {
          frame.current = 0;
          setView(viewRef.current);
        });
      }
    },
    [loaded, setView],
  );

  const chartApi = useRef<ChartApi | null>(null);
  const earlierRef = useRef<HTMLButtonElement>(null);
  const laterRef = useRef<HTMLButtonElement>(null);
  const zoomInRef = useRef<HTMLButtonElement>(null);
  const zoomOutRef = useRef<HTMLButtonElement>(null);
  /** Where focus goes once a pressed button has disabled itself (it would otherwise drop to the page). */
  const focusAfterMove = useRef<HTMLButtonElement | null>(null);
  useEffect(() => {
    focusAfterMove.current?.focus();
    focusAfterMove.current = null;
  }, [view]);
  /** A move or zoom button: if the new window disables it, focus moves to its counterpart. */
  const step = (
    next: TimeWindow,
    stopsHere: boolean,
    counterpart: RefObject<HTMLButtonElement | null>,
  ) => {
    focusAfterMove.current = stopsHere ? counterpart.current : null;
    show(next);
  };
  /** Buttons: the summary updates at once, then the chart follows. */
  const show = (next: TimeWindow) => {
    cancelAnimationFrame(frame.current);
    frame.current = 0;
    viewRef.current = next;
    setView(next);
    chartApi.current?.dispatchAction({
      type: 'dataZoom',
      dataZoomIndex: 0,
      startValue: next.start,
      endValue: next.end,
    });
  };

  const [plotWidth, setPlotWidth] = useState(0);
  const onResize = useCallback((width: number) => {
    setPlotWidth(Math.max(0, Math.round(width - PLOT_INSET_X)));
  }, []);

  const text = useMemo<ChartText>(
    () => ({
      unit: unit === 'mmol/L' ? t('glucose.unit.mmol') : t('glucose.unit.mgdl'),
      range: {
        'urgent-low': t('glucose.range.urgentLow'),
        low: t('glucose.range.low'),
        'in-range': t('glucose.range.inRange'),
        high: t('glucose.range.high'),
        'urgent-high': t('glucose.range.urgentHigh'),
      },
      belowRange: t('glucose.belowRangeLabel'),
      aboveRange: t('glucose.aboveRangeLabel'),
      carbs: (grams: number) =>
        t('glucoseChart.carbsAmount', {
          amount: new Intl.NumberFormat(locale).format(grams),
          unit: t('unit.carbs'),
        }),
      insulin: (units: number) =>
        t('glucoseChart.insulinAmount', {
          amount: new Intl.NumberFormat(locale).format(units),
          unit: t('unit.insulin'),
        }),
    }),
    [t, unit, locale],
  );

  const optionInput = useMemo<Omit<GlucoseOptionInput, 'view'>>(() => {
    const limit = gapLimit(pointAts);
    return {
      loaded,
      points,
      line: lineData(points, limit),
      runs: rangeRuns(points, limit),
      readingsByAt: new Map(sortedReadings.map((reading) => [reading.at, reading])),
      treatments: sortedTreatments,
      unit,
      thresholds,
      locale,
      text,
    };
  }, [loaded, points, pointAts, sortedReadings, sortedTreatments, unit, thresholds, locale, text]);

  // Rebuilds re-state the window the user is looking at, read when the chart draws.
  const build = useCallback(
    (theme: ChartTheme) => buildGlucoseOption({ ...optionInput, view: viewRef.current }, theme),
    [optionInput],
  );

  const marks = showsMarks(countInWindow(pointAts, view), plotWidth);
  const update = useCallback(
    (theme: ChartTheme) => marksUpdate(points, theme, marks),
    [points, marks],
  );

  const windowReadings = useMemo(
    () => sortedReadings.filter((reading) => isInWindow(reading.at, view)),
    [sortedReadings, view],
  );
  const windowTreatments = useMemo(
    () => sortedTreatments.filter((item) => isInWindow(item.at, view)),
    [sortedTreatments, view],
  );
  const summary = useMemo(
    () => summarize(windowReadings, unit, thresholds),
    [windowReadings, unit, thresholds],
  );
  const newestAt = points.at(-1)?.at;

  const [readingsOpen, setReadingsOpen] = useState(false);
  const [treatmentsOpen, setTreatmentsOpen] = useState(false);

  if (end <= start || (sortedReadings.length === 0 && sortedTreatments.length === 0)) {
    return (
      <figure aria-label={label} data-testid={testId} className={figureClasses}>
        {emptyState}
      </figure>
    );
  }

  const multiDay = spansDays(view.start, view.end);
  const timeFormat = new Intl.DateTimeFormat(locale, {
    ...(multiDay ? { weekday: 'short', day: 'numeric', month: 'short' } : {}),
    hour: '2-digit',
    minute: '2-digit',
  });
  const formatTime = (at: number) => timeFormat.format(at);
  const percent = new Intl.NumberFormat(locale, { style: 'percent', maximumFractionDigits: 0 });
  const limits = windowLimits(view, loaded);
  const presets = availablePresets(loaded);
  const rangeWord = (range: GlucoseRange) => t(`glucose.range.${RANGE_KEYS[range]}`);
  const presetLabel = (id: PresetId) => t(`glucoseChart.preset.${id}`);
  const amountText = (item: ChartTreatment) =>
    [
      item.carbs !== undefined ? text.carbs(item.carbs) : null,
      item.insulin !== undefined ? text.insulin(item.insulin) : null,
    ]
      .filter((part) => part !== null)
      .join(', ');

  const readingColumns: TableColumn<ChartReading>[] = [
    { id: 'time', label: t('glucoseChart.column.time'), cell: (item) => formatTime(item.at) },
    {
      id: 'glucose',
      label: t('glucoseChart.column.glucose'),
      cell: (item) => (
        <GlucoseValue
          mgdl={item.mgdl}
          unit={unit}
          thresholds={thresholds}
          isStale={isStale && item.at === newestAt}
          data-testid={`glucose-chart-reading-${item.id}`}
        />
      ),
    },
    {
      id: 'trend',
      label: t('glucoseChart.column.trend'),
      cell: (item) => <TrendArrow direction={item.direction} />,
    },
  ];
  const treatmentColumns: TableColumn<ChartTreatment>[] = [
    { id: 'time', label: t('glucoseChart.column.time'), cell: (item) => formatTime(item.at) },
    { id: 'amount', label: t('glucoseChart.column.amount'), cell: amountText },
    {
      id: 'notes',
      label: t('glucoseChart.column.notes'),
      cell: (item) => <span className={noteCellClasses}>{item.notes ?? ''}</span>,
    },
  ];

  return (
    <figure aria-label={label} data-testid={testId} className={figureClasses}>
      <figcaption>
        <dl data-testid="glucose-chart-summary" className={summaryClasses}>
          <div>
            <dt className={termClasses}>{t('glucoseChart.timeRange')}</dt>
            <dd data-testid="glucose-chart-time-range" className={detailClasses}>
              {timeFormat.formatRange(view.start, view.end)}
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
                  isStale={isStale && summary.last.at === newestAt}
                  data-testid="glucose-chart-last"
                />
                <span data-testid="glucose-chart-last-time">
                  {t('glucoseChart.atTime', { time: formatTime(summary.last.at) })}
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
                        range: rangeWord(range),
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

      <div className={controlsClasses}>
        <div
          role="group"
          aria-labelledby={`${testId}-presets-label`}
          data-testid="glucose-chart-presets"
          className={groupClasses}
        >
          <span id={`${testId}-presets-label`} className={groupLabelClasses}>
            {t('glucoseChart.presets')}
          </span>
          {presets.map((id) => (
            <Button
              key={id}
              variant="secondary"
              data-testid={`glucose-chart-preset-${id}`}
              onPress={() => {
                show(windowEndingAt(presetSpan(id), loaded));
              }}
            >
              {presetLabel(id)}
            </Button>
          ))}
          <Button
            variant="secondary"
            data-testid="glucose-chart-reset"
            onPress={() => {
              show(initial);
            }}
          >
            {t('glucoseChart.reset')}
          </Button>
        </div>
        <div
          role="group"
          aria-labelledby={`${testId}-navigation-label`}
          data-testid="glucose-chart-navigation"
          className={groupClasses}
        >
          <span id={`${testId}-navigation-label`} className={groupLabelClasses}>
            {t('glucoseChart.navigation')}
          </span>
          <Button
            variant="secondary"
            ref={earlierRef}
            data-testid="glucose-chart-earlier"
            isDisabled={limits.atStart}
            onPress={() => {
              const next = shiftWindow(view, -1, loaded);
              step(next, windowLimits(next, loaded).atStart, laterRef);
            }}
          >
            {t('glucoseChart.earlier')}
          </Button>
          <Button
            variant="secondary"
            ref={laterRef}
            data-testid="glucose-chart-later"
            isDisabled={limits.atEnd}
            onPress={() => {
              const next = shiftWindow(view, 1, loaded);
              step(next, windowLimits(next, loaded).atEnd, earlierRef);
            }}
          >
            {t('glucoseChart.later')}
          </Button>
          <Button
            variant="secondary"
            ref={zoomInRef}
            data-testid="glucose-chart-zoom-in"
            isDisabled={limits.atMinSpan}
            onPress={() => {
              const next = zoomWindow(view, 'in', loaded);
              step(next, windowLimits(next, loaded).atMinSpan, zoomOutRef);
            }}
          >
            {t('glucoseChart.zoomIn')}
          </Button>
          <Button
            variant="secondary"
            ref={zoomOutRef}
            data-testid="glucose-chart-zoom-out"
            isDisabled={limits.showsAll}
            onPress={() => {
              const next = zoomWindow(view, 'out', loaded);
              step(next, windowLimits(next, loaded).showsAll, zoomInRef);
            }}
          >
            {t('glucoseChart.zoomOut')}
          </Button>
        </div>
      </div>

      <LazyEChart
        sizeClassName={plotClassName}
        data-testid="glucose-chart-plot"
        build={build}
        update={update}
        onDataZoom={onDataZoom}
        onResize={onResize}
        apiRef={chartApi}
      />

      <ul
        aria-label={t('glucoseChart.legend')}
        data-testid="glucose-chart-legend"
        className={legendClasses}
      >
        {RANGES.map((range) => (
          <li key={range} className={legendItemClasses}>
            <span className={`${legendMarkClasses} ${rangeColorClasses[range]}`}>
              <PathMark path={RANGE_MARK_PATHS[range]} className={legendSvgClasses} />
            </span>
            {rangeWord(range)}
          </li>
        ))}
        <li className={legendItemClasses}>
          <span className={`${legendMarkClasses} ${rangeColorClasses['in-range']}`}>
            <svg
              viewBox="0 0 20 20"
              className={legendSvgClasses}
              aria-hidden="true"
              focusable="false"
            >
              <rect x="1" y="5" width="18" height="10" rx="2" fill="currentColor" opacity="0.3" />
              <rect x="1" y="5" width="18" height="10" rx="2" fill="none" stroke="currentColor" />
            </svg>
          </span>
          {t('glucoseChart.legendItem.targetRange')}
        </li>
        <li className={legendItemClasses}>
          <span className={`${legendMarkClasses} ${rangeColorClasses['urgent-low']}`}>
            <svg
              viewBox="0 0 20 20"
              className={legendSvgClasses}
              aria-hidden="true"
              focusable="false"
            >
              <path d="M1 10H19" stroke="currentColor" strokeWidth="2" strokeDasharray="4 3" />
            </svg>
          </span>
          {t('glucoseChart.legendItem.urgentLimits')}
        </li>
        {sortedTreatments.length > 0 &&
          TREATMENT_MARKS.map((mark) => (
            <li key={mark} className={legendItemClasses}>
              <span className={`${legendMarkClasses} ${treatmentColorClasses[mark]}`}>
                <PathMark path={TREATMENT_MARK_PATHS[mark]} className={legendSvgClasses} />
              </span>
              {t(`glucoseChart.legendItem.${mark}`)}
            </li>
          ))}
      </ul>

      <Disclosure
        title={t('glucoseChart.readingsTitle')}
        headingLevel={headingLevel}
        isExpanded={readingsOpen}
        onExpandedChange={setReadingsOpen}
        data-testid="glucose-chart-readings"
      >
        {readingsOpen && (
          <Table
            aria-label={t('glucoseChart.readingsTitle')}
            columns={readingColumns}
            items={windowReadings.toReversed()}
            emptyState={<EmptyState title={t('glucoseChart.noReadingsInWindow')} />}
            data-testid="glucose-chart-readings-table"
          />
        )}
      </Disclosure>
      {sortedTreatments.length > 0 && (
        <Disclosure
          title={t('glucoseChart.treatmentsTitle')}
          headingLevel={headingLevel}
          isExpanded={treatmentsOpen}
          onExpandedChange={setTreatmentsOpen}
          data-testid="glucose-chart-treatments"
        >
          {treatmentsOpen && (
            <Table
              aria-label={t('glucoseChart.treatmentsTitle')}
              columns={treatmentColumns}
              items={windowTreatments.toReversed()}
              emptyState={<EmptyState title={t('glucoseChart.noTreatmentsInWindow')} />}
              data-testid="glucose-chart-treatments-table"
            />
          )}
        </Disclosure>
      )}
    </figure>
  );
}
