import {
  useCallback,
  useDeferredValue,
  useEffect,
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
import type { DisclosureHeadingLevel } from '../Disclosure/Disclosure';
import { sameWindow } from '../Chart/timeWindow';
import { RANGE_MARK_PATHS, TREATMENT_MARK_PATHS, TREATMENT_MARKS } from '../Marks/glucoseMarkPaths';
import { PathMark } from '../Marks/PathMark';
import {
  availablePresets,
  carryWindow,
  DAY_MS,
  gapLimit,
  glucoseScaleMax,
  isInWindow,
  lineData,
  NIGHT_FROM_HOUR,
  NIGHT_TO_HOUR,
  nightBands,
  plotPoints,
  presetSpan,
  RANGE_KEYS,
  RANGES,
  rangeRuns,
  shiftWindow,
  sortedInWindow,
  windowEndingAt,
  windowLimits,
  zoomWindow,
  type ChartReading,
  type ChartTreatment,
  type PresetId,
  type TimeWindow,
} from './model';
import type { WindowRequest } from './GlucosePlot';
import { ChartSummary } from './ChartSummary';
import { ChartTables } from './ChartTables';
import { LazyGlucosePlot } from './LazyGlucosePlot';
import type { ChartText, PlotModel } from './plotOptions';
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
  /** Caller decides; marks the newest reading when the window shows it (and stops its pulse). */
  isStale?: boolean;
  /** The caller's clock (epoch ms): a "now" line when it lies in the loaded range. */
  now?: number;
  /**
   * The user settled on a window: a gesture or slider drag ended, or a button was pressed. The page writes
   * it to the URL here (history replace), never during a drag.
   */
  onWindowCommit?: (window: TimeWindow) => void;
  /** Shown instead of the chart when nothing lies in the loaded range (or `end <= start`). */
  emptyState: ReactNode;
  /** Accessible name of the figure, translated by the caller. */
  label: string;
  /** Level of the table headings. Default 3. */
  headingLevel?: DisclosureHeadingLevel;
  'data-testid'?: string;
}

/** The default for `treatments`: one array for every render, so the plot model stays memoized. */
const NO_TREATMENTS: readonly ChartTreatment[] = [];

const figureClasses = 'flex min-w-0 flex-col gap-4';
const controlsClasses = 'flex flex-col gap-2 sm:flex-row sm:flex-wrap sm:gap-6';
const groupClasses = 'flex flex-wrap items-center gap-2';
const groupLabelClasses = 'w-full text-sm text-muted sm:w-auto';
const plotClassName = 'h-96 w-full';
const legendClasses = 'flex flex-wrap gap-x-4 gap-y-1 text-sm text-on-surface';
const legendItemClasses = 'inline-flex items-center gap-1';
const legendMarkClasses = 'inline-flex size-4 shrink-0';
const legendSvgClasses = 'size-4';
/** Tints are left out under forced colours, so their legend items are too. */
const legendTintItemClasses = 'inline-flex items-center gap-1 forced-colors:hidden';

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

/**
 * Glucose over time on uPlot: a range-coloured line, zoom (Ctrl/⌘ + wheel, pinch, buttons), pan (drag,
 * buttons), presets, an overview slider with a time-in-range strip, target band and urgent limits, night
 * shading, a "now" line, range shapes when zoomed in, and a treatment lane. The canvas is `aria-hidden`; the summary of the visible window and the tables are its
 * accessible form. Live regions belong to the page.
 */
export function GlucoseChart({
  readings,
  treatments = NO_TREATMENTS,
  start,
  end,
  initialSpan = DAY_MS,
  unit,
  thresholds = DEFAULT_THRESHOLDS,
  isStale = false,
  now,
  onWindowCommit,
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
  // `held`: the window the tables keep while a gesture moves the view (null when none does).
  const [viewState, setViewState] = useState<{
    initialSpan: number;
    loaded: TimeWindow;
    view: TimeWindow;
    held: TimeWindow | null;
  }>({ initialSpan, loaded, view: initial, held: null });
  // Windows asked for by the buttons, presets and these resets; the plot eases to each one with `ease`.
  const [request, setRequest] = useState<WindowRequest>({ window: initial, seq: 0, ease: false });
  let view = viewState.view;
  if (viewState.initialSpan !== initialSpan || !sameWindow(viewState.loaded, loaded)) {
    view =
      viewState.initialSpan === initialSpan
        ? carryWindow(viewState.view, viewState.loaded, loaded)
        : initial;
    setViewState({ initialSpan, loaded, view, held: null });
    setRequest({ window: view, seq: request.seq + 1, ease: false });
  }
  // Buttons set the view at once, and the tables follow it.
  const setView = useCallback((next: TimeWindow) => {
    setViewState((state) =>
      sameWindow(state.view, next) && !state.held ? state : { ...state, view: next, held: null },
    );
  }, []);
  // Gestures report at most once per frame. The summary follows at lower priority; the tables (long lists) keep
  // the window from before the gesture until it ends, so a drag stays smooth with a table open.
  const setGestureView = useCallback((next: TimeWindow) => {
    setViewState((state) =>
      sameWindow(state.view, next)
        ? state
        : { ...state, view: next, held: state.held ?? state.view },
    );
  }, []);
  const shown = useDeferredValue(view);
  const tableWindow = viewState.held ?? shown;

  const commitRef = useRef(onWindowCommit);
  useEffect(() => {
    commitRef.current = onWindowCommit;
  });
  const onCommit = useCallback((window: TimeWindow) => {
    commitRef.current?.(window);
  }, []);
  const onGestureCommit = useCallback(
    (window: TimeWindow) => {
      setViewState((state) => (state.held ? { ...state, held: null } : state));
      onCommit(window);
    },
    [onCommit],
  );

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
  /** Buttons: the summary updates at once, the plot eases to the window. */
  const show = (next: TimeWindow) => {
    setView(next);
    setRequest((previous) => ({ window: next, seq: previous.seq + 1, ease: true }));
    onCommit(next);
  };

  const text = useMemo<ChartText>(
    () => ({
      unit: unit === 'mmol/L' ? t('common.unit.mmol') : t('common.unit.mgdl'),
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
          unit: t('common.unit.carbs'),
        }),
      insulin: (units: number) =>
        t('glucoseChart.insulinAmount', {
          amount: new Intl.NumberFormat(locale).format(units),
          unit: t('common.unit.insulin'),
        }),
    }),
    [t, unit, locale],
  );

  const plotModel = useMemo<PlotModel>(() => {
    const limit = gapLimit(pointAts);
    const data = lineData(points, limit);
    return {
      loaded,
      // uPlot needs an x range to draw axes and treatments when there are no readings.
      data:
        data[0].length > 0
          ? data
          : [
              [loaded.start, loaded.end],
              [null, null],
            ],
      points,
      pointAts,
      runs: rangeRuns(points, limit),
      readingsByAt: new Map(sortedReadings.map((reading) => [reading.at, reading])),
      treatments: sortedTreatments,
      nights: nightBands(loaded),
      thresholds,
      scaleMax: glucoseScaleMax(points, thresholds.bgHigh),
      unit,
      locale,
      text,
      now,
    };
  }, [
    loaded,
    points,
    pointAts,
    sortedReadings,
    sortedTreatments,
    unit,
    thresholds,
    locale,
    text,
    now,
  ]);

  const windowReadings = useMemo(
    () => sortedReadings.filter((reading) => isInWindow(reading.at, shown)),
    [sortedReadings, shown],
  );
  const tableReadings = useMemo(
    () => sortedReadings.filter((reading) => isInWindow(reading.at, tableWindow)),
    [sortedReadings, tableWindow],
  );
  const tableTreatments = useMemo(
    () => sortedTreatments.filter((item) => isInWindow(item.at, tableWindow)),
    [sortedTreatments, tableWindow],
  );
  const summary = useMemo(
    () => summarize(windowReadings, unit, thresholds),
    [windowReadings, unit, thresholds],
  );
  const newestAt = points.at(-1)?.at;
  // Built once per locale and day span, not on each of the renders a drag causes.
  const multiDay = spansDays(shown.start, shown.end);
  const formats = useMemo(
    () => ({
      timeFormat: new Intl.DateTimeFormat(locale, {
        ...(multiDay ? { weekday: 'short', day: 'numeric', month: 'short' } : {}),
        hour: '2-digit',
        minute: '2-digit',
      }),
      percent: new Intl.NumberFormat(locale, { style: 'percent', maximumFractionDigits: 0 }),
      clock: new Intl.DateTimeFormat(locale, { hour: '2-digit', minute: '2-digit' }),
    }),
    [locale, multiDay],
  );

  const [readingsOpen, setReadingsOpen] = useState(false);
  const [treatmentsOpen, setTreatmentsOpen] = useState(false);

  if (end <= start || (sortedReadings.length === 0 && sortedTreatments.length === 0)) {
    return (
      <figure aria-label={label} data-testid={testId} className={figureClasses}>
        {emptyState}
      </figure>
    );
  }

  const { timeFormat, percent, clock } = formats;
  const limits = windowLimits(view, loaded);
  const hourText = (hour: number) => clock.format(new Date(2000, 0, 1, hour));
  const showsNow = now !== undefined && now >= loaded.start && now <= loaded.end;
  const presets = availablePresets(loaded);
  const rangeWord = (range: GlucoseRange) => t(`glucose.range.${RANGE_KEYS[range]}`);
  const presetLabel = (id: PresetId) => t(`glucoseChart.preset.${id}`);
  return (
    <figure aria-label={label} data-testid={testId} className={figureClasses}>
      <ChartSummary
        window={shown}
        summary={summary}
        unit={unit}
        thresholds={thresholds}
        lastIsStale={isStale && summary.last?.at === newestAt}
        timeFormat={timeFormat}
        percent={percent}
        locale={locale}
      />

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

      <LazyGlucosePlot
        sizeClassName={plotClassName}
        data-testid="glucose-chart-plot"
        model={plotModel}
        request={request}
        isStale={isStale}
        onWindowChange={setGestureView}
        onWindowCommit={onGestureCommit}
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
        <li className={legendTintItemClasses} data-testid="glucose-chart-legend-target">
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
        <li className={legendTintItemClasses} data-testid="glucose-chart-legend-night">
          <span className={`${legendMarkClasses} text-muted`}>
            <svg
              viewBox="0 0 20 20"
              className={legendSvgClasses}
              aria-hidden="true"
              focusable="false"
            >
              <rect x="1" y="1" width="18" height="18" rx="2" fill="currentColor" opacity="0.25" />
            </svg>
          </span>
          {t('glucoseChart.legendItem.night', {
            from: hourText(NIGHT_FROM_HOUR),
            to: hourText(NIGHT_TO_HOUR),
          })}
        </li>
        {showsNow && (
          <li className={legendItemClasses} data-testid="glucose-chart-legend-now">
            <span className={`${legendMarkClasses} text-on-surface`}>
              <svg
                viewBox="0 0 20 20"
                className={legendSvgClasses}
                aria-hidden="true"
                focusable="false"
              >
                <path d="M10 1V19" stroke="currentColor" strokeWidth="2" strokeDasharray="4 3" />
              </svg>
            </span>
            {t('glucoseChart.legendItem.now')}
          </li>
        )}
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

      <ChartTables
        readings={tableReadings}
        treatments={tableTreatments}
        hasTreatments={sortedTreatments.length > 0}
        unit={unit}
        thresholds={thresholds}
        staleAt={isStale ? newestAt : undefined}
        timeFormat={timeFormat}
        text={text}
        headingLevel={headingLevel}
        readingsOpen={readingsOpen}
        onReadingsOpenChange={setReadingsOpen}
        treatmentsOpen={treatmentsOpen}
        onTreatmentsOpenChange={setTreatmentsOpen}
      />
    </figure>
  );
}
