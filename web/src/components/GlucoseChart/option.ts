// The ECharts option for GlucoseChart: configuration only, plus the tooltip's DOM. No ECharts runtime import.
import type { LineSeriesOption } from 'echarts/charts';
import {
  readGlucose,
  toDisplay,
  type GlucoseRange,
  type GlucoseUnit,
  type Thresholds,
} from '../../glucose/format';
import { CHART_SIZES, withAlpha, type ChartTheme } from '../EChart/theme';
import type { ChartOption } from '../EChart/types';
import {
  RANGE_MARK_PATHS,
  TREATMENT_MARK_PATHS,
  TREATMENT_MARKS,
  type MarkPath,
  type TreatmentMark,
} from '../Marks/glucoseMarkPaths';
import {
  glucoseScaleMax,
  MIN_SPAN_MS,
  Y_MIN_MGDL,
  type ChartReading,
  type ChartTreatment,
  type PlotPoint,
  type RangeRun,
  type TimeWindow,
} from './model';

/** Translated text the option needs; built by the component with `t()`. */
export interface ChartText {
  unit: string;
  range: Record<GlucoseRange, string>;
  belowRange: string;
  aboveRange: string;
  /** Amount with unit, e.g. "Carbs: 45 g". */
  carbs: (grams: number) => string;
  insulin: (units: number) => string;
}

export interface GlucoseOptionInput {
  loaded: TimeWindow;
  /** The window to show; a rebuild keeps the user's current window. */
  view: TimeWindow;
  /** Plottable readings in the loaded range, ascending. */
  points: readonly PlotPoint[];
  /** Main line data with `null` at gaps. */
  line: readonly [number, number | null][];
  runs: readonly RangeRun[];
  /** Readings in the loaded range by time, for the tooltip. */
  readingsByAt: ReadonlyMap<number, ChartReading>;
  treatments: readonly ChartTreatment[];
  unit: GlucoseUnit;
  thresholds: Thresholds;
  locale: string;
  text: ChartText;
}

/** Series order; visualMaps refer to series by index. */
export const SERIES = {
  line: 0,
  marks: 1,
  treatments: 2,
  overview: 3,
  strip: 4,
} as const;

const PLOT_LEFT = CHART_SIZES.insetLeft;
const PLOT_RIGHT = CHART_SIZES.insetRight;
/** Horizontal space the plot loses to the y labels and the right padding. */
export const PLOT_INSET_X = PLOT_LEFT + PLOT_RIGHT;

/** The overview's own scale: room for the strip under the glucose range. */
const OVERVIEW_Y_MIN = -30;
const STRIP_Y = -18;

const LANE_ROWS = TREATMENT_MARKS;

export const TOOLTIP_TEST_ID = 'glucose-chart-tooltip';

/** Tooltip card: theme tokens through classes (ECharts' own tooltip chrome is turned off). */
const tooltipClasses =
  'flex flex-col gap-1 rounded-md border border-border bg-surface-raised px-3 py-2 text-sm text-on-surface shadow-md';
const tooltipTimeClasses = 'text-muted';
const tooltipValueClasses = 'font-semibold';

function pathSymbol(path: MarkPath): string {
  return `path://${path.d}`;
}

function markStyle(path: MarkPath, color: string) {
  return path.outlined
    ? { color: 'transparent', borderColor: color, borderWidth: CHART_SIZES.stroke }
    : { color, borderWidth: 0 };
}

function treatmentColor(mark: TreatmentMark, theme: ChartTheme): string {
  switch (mark) {
    case 'carbs':
      return theme.accent;
    case 'insulin':
      return theme.primary;
    case 'note':
      return theme.onSurface;
  }
}

/** Threshold label in the display unit (mmol/L with one decimal), in the active locale. */
export function thresholdLabel(mgdl: number, unit: GlucoseUnit, locale: string): string {
  const digits = unit === 'mmol/L' ? 1 : 0;
  return new Intl.NumberFormat(locale, {
    minimumFractionDigits: digits,
    maximumFractionDigits: digits,
  }).format(toDisplay(mgdl, unit));
}

/** Time-axis label: the date at local midnight, otherwise the local time. */
export function timeLabel(at: number, locale: string): string {
  const date = new Date(at);
  if (date.getHours() === 0 && date.getMinutes() === 0) {
    return new Intl.DateTimeFormat(locale, {
      weekday: 'short',
      day: 'numeric',
      month: 'short',
    }).format(date);
  }
  return new Intl.DateTimeFormat(locale, { hour: '2-digit', minute: '2-digit' }).format(date);
}

function tooltipTime(at: number, locale: string): string {
  return new Intl.DateTimeFormat(locale, {
    weekday: 'short',
    day: 'numeric',
    month: 'short',
    hour: '2-digit',
    minute: '2-digit',
  }).format(at);
}

function line(text: string, className?: string): HTMLParagraphElement {
  const element = document.createElement('p');
  element.textContent = text;
  if (className) {
    element.className = className;
  }
  return element;
}

/** One reading's tooltip text (value, unit and range word, or the sensor-range words). */
export function readingText(
  reading: ChartReading,
  input: Pick<GlucoseOptionInput, 'unit' | 'locale' | 'text' | 'thresholds'>,
  range: GlucoseRange | undefined,
): string | null {
  const parsed = readGlucose(reading.mgdl, input.unit, input.locale);
  switch (parsed.kind) {
    case 'value':
      return `${parsed.text} ${input.text.unit}, ${range ? input.text.range[range] : ''}`.trim();
    case 'below-range':
      return input.text.belowRange;
    case 'above-range':
      return input.text.aboveRange;
    default:
      return null;
  }
}

/** Treatment lines for the tooltip: amounts with units, then the note as plain text. */
export function treatmentLines(treatment: ChartTreatment, text: ChartText): string[] {
  const lines: string[] = [];
  if (treatment.carbs !== undefined) {
    lines.push(text.carbs(treatment.carbs));
  }
  if (treatment.insulin !== undefined) {
    lines.push(text.insulin(treatment.insulin));
  }
  if (treatment.notes) {
    lines.push(treatment.notes);
  }
  return lines;
}

interface TooltipParam {
  seriesId?: string;
  name?: string;
  value?: unknown;
}

/**
 * The tooltip card as DOM nodes (text via `textContent`, styling via classes). An HTML string would be
 * parsed with `innerHTML`, and ECharts' default markers carry `style=""`, which `style-src 'self'` blocks.
 */
export function tooltipElement(
  params: readonly TooltipParam[],
  input: GlucoseOptionInput,
): HTMLElement | string {
  const card = document.createElement('div');
  card.className = tooltipClasses;
  card.dataset.testid = TOOLTIP_TEST_ID;
  const rangeByAt = new Map(input.points.map((point) => [point.at, point.range]));
  let at: number | undefined;
  for (const param of params) {
    const value = Array.isArray(param.value) ? (param.value as unknown[]) : [];
    const time = typeof value[0] === 'number' ? value[0] : undefined;
    if (time === undefined) {
      continue;
    }
    if (param.seriesId === 'glucose-line' && value[1] !== null) {
      const reading = input.readingsByAt.get(time);
      const text = reading ? readingText(reading, input, rangeByAt.get(time)) : null;
      if (text) {
        at ??= time;
        card.append(line(text, tooltipValueClasses));
      }
    }
    if (param.seriesId === 'treatments') {
      const treatment = input.treatments.find((item) => item.id === param.name);
      if (treatment) {
        at ??= treatment.at;
        for (const text of treatmentLines(treatment, input.text)) {
          card.append(line(text));
        }
      }
    }
  }
  if (at === undefined) {
    return '';
  }
  card.prepend(line(tooltipTime(at, input.locale), tooltipTimeClasses));
  return card;
}

/** Target band and urgent limits, drawn on a grid's glucose scale. */
function thresholdMarks(
  thresholds: Thresholds,
  theme: ChartTheme,
): Pick<LineSeriesOption, 'markArea' | 'markLine'> {
  return {
    markArea: {
      silent: true,
      data: [
        [
          {
            yAxis: thresholds.bgTargetBottom,
            itemStyle: { color: withAlpha(theme.range['in-range'], CHART_SIZES.bandAlpha) },
          },
          { yAxis: thresholds.bgTargetTop },
        ],
      ],
    },
    markLine: {
      silent: true,
      symbol: 'none',
      animation: false,
      label: { show: false },
      data: [
        {
          yAxis: thresholds.bgLow,
          lineStyle: {
            color: theme.range['urgent-low'],
            type: 'dashed' as const,
            width: CHART_SIZES.stroke,
          },
        },
        {
          yAxis: thresholds.bgHigh,
          lineStyle: {
            color: theme.range['urgent-high'],
            type: 'dashed' as const,
            width: CHART_SIZES.stroke,
          },
        },
      ],
    },
  };
}

/** The pieces that colour the overview line by its value (thresholds in mg/dL). */
function thresholdPieces(thresholds: Thresholds, theme: ChartTheme) {
  return [
    { lt: thresholds.bgLow, color: theme.range['urgent-low'] },
    { gte: thresholds.bgLow, lt: thresholds.bgTargetBottom, color: theme.range.low },
    {
      gte: thresholds.bgTargetBottom,
      lte: thresholds.bgTargetTop,
      color: theme.range['in-range'],
    },
    { gt: thresholds.bgTargetTop, lte: thresholds.bgHigh, color: theme.range.high },
    { gt: thresholds.bgHigh, color: theme.range['urgent-high'] },
  ];
}

/** Vertical layout in px from the bottom of the chart: overview, time labels, treatment lane, plot. */
function layout(theme: ChartTheme, hasTreatments: boolean) {
  const overviewBottom = CHART_SIZES.gapSmall;
  const labels = Math.ceil(theme.fontSize * 1.5) + CHART_SIZES.gap;
  const laneBottom = overviewBottom + CHART_SIZES.overview + CHART_SIZES.gap + labels;
  const laneHeight = hasTreatments ? CHART_SIZES.laneRow * LANE_ROWS.length : 0;
  return {
    overviewBottom,
    laneBottom,
    laneHeight,
    plotBottom: laneBottom + laneHeight + (hasTreatments ? CHART_SIZES.gapSmall : 0),
    plotTop: Math.ceil(theme.fontSize * 1.5) + CHART_SIZES.gapLarge,
  };
}

export function buildGlucoseOption(input: GlucoseOptionInput, theme: ChartTheme): ChartOption {
  const { loaded, view, thresholds } = input;
  const hasTreatments = input.treatments.length > 0;
  const box = layout(theme, hasTreatments);
  const scaleMax = glucoseScaleMax(input.points, thresholds.bgHigh);
  const textStyle = { fontFamily: theme.fontFamily, fontSize: theme.fontSize, color: theme.muted };
  const zoom = {
    xAxisIndex: [0, 1],
    // Only readings in the window feed sampling, so the sampling rate follows what is visible.
    filterMode: 'weakFilter' as const,
    startValue: view.start,
    endValue: view.end,
    minValueSpan: MIN_SPAN_MS,
    throttle: 0,
  };

  return {
    animation: !theme.reducedMotion,
    animationDuration: CHART_SIZES.animation,
    animationDurationUpdate: CHART_SIZES.animationUpdate,
    textStyle,
    grid: [
      { id: 'plot', left: PLOT_LEFT, right: PLOT_RIGHT, top: box.plotTop, bottom: box.plotBottom },
      {
        id: 'lane',
        left: PLOT_LEFT,
        right: PLOT_RIGHT,
        bottom: box.laneBottom,
        height: box.laneHeight,
      },
      {
        id: 'overview',
        left: PLOT_LEFT,
        right: PLOT_RIGHT,
        bottom: box.overviewBottom,
        height: CHART_SIZES.overview,
      },
    ],
    xAxis: [
      {
        id: 'plot-time',
        type: 'time',
        gridIndex: 0,
        min: loaded.start,
        max: loaded.end,
        axisLabel: { show: false },
        axisTick: { show: false },
        axisLine: { lineStyle: { color: theme.border } },
        splitLine: { show: false },
      },
      {
        id: 'lane-time',
        type: 'time',
        gridIndex: 1,
        min: loaded.start,
        max: loaded.end,
        axisLabel: {
          ...textStyle,
          hideOverlap: true,
          formatter: (value: number) => timeLabel(value, input.locale),
        },
        axisTick: { show: false },
        axisLine: { show: hasTreatments, lineStyle: { color: theme.border } },
        splitLine: { show: false },
      },
      {
        id: 'overview-time',
        type: 'time',
        gridIndex: 2,
        min: loaded.start,
        max: loaded.end,
        show: false,
      },
    ],
    yAxis: [
      {
        id: 'glucose',
        type: 'value',
        gridIndex: 0,
        min: Y_MIN_MGDL,
        max: scaleMax,
        name: input.text.unit,
        nameLocation: 'end',
        nameGap: CHART_SIZES.gap,
        nameTextStyle: { ...textStyle, align: 'left' },
        axisLabel: {
          ...textStyle,
          customValues: [
            thresholds.bgLow,
            thresholds.bgTargetBottom,
            thresholds.bgTargetTop,
            thresholds.bgHigh,
          ],
          formatter: (value: number) => thresholdLabel(value, input.unit, input.locale),
        },
        axisTick: { show: false },
        axisLine: { show: false },
        splitLine: { show: false },
      },
      {
        id: 'lane-rows',
        type: 'category',
        gridIndex: 1,
        data: [...LANE_ROWS],
        show: false,
      },
      {
        id: 'overview-glucose',
        type: 'value',
        gridIndex: 2,
        min: OVERVIEW_Y_MIN,
        max: scaleMax,
        show: false,
      },
    ],
    axisPointer: { link: [{ xAxisIndex: [0, 1] }] },
    tooltip: {
      trigger: 'axis',
      confine: true,
      enterable: false,
      // ECharts' own card is turned off; the formatter's element carries the theme classes.
      backgroundColor: 'transparent',
      borderWidth: 0,
      padding: 0,
      shadowBlur: 0,
      shadowColor: 'transparent',
      transitionDuration: theme.reducedMotion ? 0 : 0.2,
      axisPointer: {
        type: 'line',
        label: { show: false },
        lineStyle: { color: theme.muted, type: 'dashed', width: CHART_SIZES.pointer },
      },
      formatter: (params) => tooltipElement(Array.isArray(params) ? params : [params], input),
    },
    dataZoom: [
      { id: 'zoom-inside', type: 'inside', ...zoom, zoomOnMouseWheel: true, moveOnMouseMove: true },
      {
        id: 'zoom-slider',
        type: 'slider',
        ...zoom,
        left: PLOT_LEFT,
        right: PLOT_RIGHT,
        bottom: box.overviewBottom,
        height: CHART_SIZES.overview,
        showDataShadow: false,
        showDetail: false,
        brushSelect: false,
        moveHandleSize: 0,
        backgroundColor: 'transparent',
        borderColor: theme.border,
        borderRadius: CHART_SIZES.radius,
        fillerColor: withAlpha(theme.primary, CHART_SIZES.windowAlpha),
        handleSize: '100%',
        handleStyle: {
          color: theme.surfaceRaised,
          borderColor: theme.primary,
          borderWidth: CHART_SIZES.stroke,
        },
        emphasis: {
          handleStyle: { borderColor: theme.primary, borderWidth: CHART_SIZES.line },
        },
        dataBackground: { lineStyle: { opacity: 0 }, areaStyle: { opacity: 0 } },
        selectedDataBackground: { lineStyle: { opacity: 0 }, areaStyle: { opacity: 0 } },
        textStyle,
      },
    ],
    visualMap: [
      {
        id: 'overview-range',
        type: 'piecewise',
        show: false,
        seriesIndex: SERIES.overview,
        dimension: 1,
        pieces: thresholdPieces(thresholds, theme),
      },
      {
        id: 'strip-range',
        type: 'piecewise',
        show: false,
        seriesIndex: SERIES.strip,
        dimension: 0,
        pieces: input.runs.map((run) => ({
          gte: run.start,
          lte: run.end,
          color: theme.range[run.range],
        })),
        outOfRange: { color: 'transparent' },
      },
    ],
    series: [
      {
        id: 'glucose-line',
        type: 'line',
        xAxisIndex: 0,
        yAxisIndex: 0,
        data: input.line as [number, number | null][],
        showSymbol: false,
        connectNulls: false,
        // Keeps each bucket's lowest and highest reading, so a short low is never sampled away.
        sampling: 'minmax',
        lineStyle: { color: theme.primary, width: CHART_SIZES.line },
        itemStyle: { color: theme.primary },
        emphasis: { disabled: true },
        ...thresholdMarks(thresholds, theme),
      },
      {
        id: 'glucose-marks',
        type: 'scatter',
        xAxisIndex: 0,
        yAxisIndex: 0,
        data: [],
        silent: true,
        symbolSize: CHART_SIZES.mark,
        symbolKeepAspect: true,
      },
      {
        id: 'treatments',
        type: 'scatter',
        xAxisIndex: 1,
        yAxisIndex: 1,
        symbolSize: CHART_SIZES.mark,
        symbolKeepAspect: true,
        emphasis: { disabled: true },
        data: input.treatments.flatMap((treatment) =>
          LANE_ROWS.filter((mark) =>
            mark === 'carbs'
              ? treatment.carbs !== undefined
              : mark === 'insulin'
                ? treatment.insulin !== undefined
                : Boolean(treatment.notes),
          ).map((mark) => ({
            name: treatment.id,
            value: [treatment.at, mark],
            symbol: pathSymbol(TREATMENT_MARK_PATHS[mark]),
            itemStyle: markStyle(TREATMENT_MARK_PATHS[mark], treatmentColor(mark, theme)),
          })),
        ),
      },
      {
        id: 'overview-line',
        type: 'line',
        xAxisIndex: 2,
        yAxisIndex: 2,
        data: input.line as [number, number | null][],
        showSymbol: false,
        connectNulls: false,
        sampling: 'minmax',
        silent: true,
        lineStyle: { width: CHART_SIZES.stroke },
        ...thresholdMarks(thresholds, theme),
      },
      {
        id: 'tir-strip',
        type: 'line',
        xAxisIndex: 2,
        yAxisIndex: 2,
        data: input.line.map(([at, value]) => [at, value === null ? null : STRIP_Y]),
        showSymbol: false,
        connectNulls: false,
        silent: true,
        lineStyle: { width: CHART_SIZES.strip, cap: 'butt' },
      },
    ],
  };
}

/** Marks mode: the line hides and every reading becomes its range shape in its range colour. */
export function marksUpdate(
  points: readonly PlotPoint[],
  theme: ChartTheme,
  showMarks: boolean,
): ChartOption {
  return {
    series: [
      { id: 'glucose-line', lineStyle: { opacity: showMarks ? 0 : 1 } },
      {
        id: 'glucose-marks',
        data: showMarks
          ? points.map((point) => {
              const path = RANGE_MARK_PATHS[point.range];
              return {
                value: [point.at, point.y],
                symbol: pathSymbol(path),
                itemStyle: markStyle(path, theme.range[point.range]),
              };
            })
          : [],
      },
    ],
  };
}
