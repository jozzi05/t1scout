// uPlot options for the glucose plot and its overview, plus the tooltip's DOM. Configuration and drawing only:
// the uPlot import is type-only, so this module adds nothing to a bundle on its own. Unit-tested in
// plotOptions.test.ts.
import type uPlot from 'uplot';

import {
  readGlucose,
  toDisplay,
  type GlucoseRange,
  type GlucoseUnit,
  type Thresholds,
} from '../../glucose/format';
import { CHART_SIZES, withAlpha, type ChartTheme } from '../Chart/theme';
import type { TimeWindow } from '../Chart/timeWindow';
import {
  RANGE_MARK_PATHS,
  TREATMENT_MARK_PATHS,
  TREATMENT_MARKS,
  type TreatmentMark,
} from '../Marks/glucoseMarkPaths';
import {
  countInWindow,
  rangeStops,
  showsMarks,
  Y_MIN_MGDL,
  type ChartReading,
  type ChartTreatment,
  type PlotPoint,
  type RangeRun,
} from './model';
import {
  drawMark,
  fillTimeBands,
  fillValueBand,
  inPlot,
  pxRatio,
  timeLine,
  valueLine,
  verticalGradient,
} from './paint';

/** Translated text the plot needs; built by the component with `t()`. */
export interface ChartText {
  unit: string;
  range: Record<GlucoseRange, string>;
  belowRange: string;
  aboveRange: string;
  /** Amount with unit, e.g. "Carbs: 45 g". */
  carbs: (grams: number) => string;
  insulin: (units: number) => string;
}

/** Everything the plot draws, prepared by the component (memoised) from its props. */
export interface PlotModel {
  loaded: TimeWindow;
  /** uPlot data: times and mg/dL values, `null` at gaps. */
  data: [number[], (number | null)[]];
  /** Drawable readings, ascending. */
  points: readonly PlotPoint[];
  /** Their times, for counting the visible readings. */
  pointAts: readonly number[];
  runs: readonly RangeRun[];
  /** Readings in the loaded range by time, for the tooltip. */
  readingsByAt: ReadonlyMap<number, ChartReading>;
  treatments: readonly ChartTreatment[];
  nights: readonly TimeWindow[];
  thresholds: Thresholds;
  /** Top of the glucose scale, mg/dL. */
  scaleMax: number;
  unit: GlucoseUnit;
  locale: string;
  text: ChartText;
  /** Caller's clock, epoch ms. */
  now?: number | undefined;
}

/** Read at every draw, so new data, colours or `now` need only `setData` or `redraw`, not new options. */
export interface PlotLive {
  model: PlotModel;
  theme: ChartTheme;
}

export const PLOT_LEFT = CHART_SIZES.insetLeft;
export const PLOT_RIGHT = CHART_SIZES.insetRight;
/** Horizontal space the plot loses to the y labels and the right padding. */
export const PLOT_INSET_X = PLOT_LEFT + PLOT_RIGHT;

export const TOOLTIP_TEST_ID = 'glucose-chart-tooltip';

/**
 * Tooltip card: theme tokens through classes, built as DOM nodes (never an HTML string). Its width is capped, so a
 * long note wraps instead of running past the chart.
 */
const tooltipClasses =
  'flex max-w-xs flex-col gap-1 rounded-md border border-border bg-surface-raised px-3 py-2 text-sm text-on-surface shadow-md';
const tooltipTimeClasses = 'whitespace-nowrap text-muted';
const tooltipValueClasses = 'whitespace-nowrap font-semibold';
const tooltipNoteClasses = 'break-words';

interface LocaleFormats {
  threshold: Record<GlucoseUnit, Intl.NumberFormat>;
  day: Intl.DateTimeFormat;
  time: Intl.DateTimeFormat;
  tooltip: Intl.DateTimeFormat;
}

const localeFormats = new Map<string, LocaleFormats>();

/** Formats per locale, built once: axis labels are formatted on every redraw, which is every frame of a drag. */
function formatsFor(locale: string): LocaleFormats {
  let formats = localeFormats.get(locale);
  if (!formats) {
    const fixed = (digits: number) =>
      new Intl.NumberFormat(locale, {
        minimumFractionDigits: digits,
        maximumFractionDigits: digits,
      });
    formats = {
      threshold: { 'mg/dL': fixed(0), 'mmol/L': fixed(1) },
      day: new Intl.DateTimeFormat(locale, { weekday: 'short', day: 'numeric', month: 'short' }),
      time: new Intl.DateTimeFormat(locale, { hour: '2-digit', minute: '2-digit' }),
      tooltip: new Intl.DateTimeFormat(locale, {
        weekday: 'short',
        day: 'numeric',
        month: 'short',
        hour: '2-digit',
        minute: '2-digit',
      }),
    };
    localeFormats.set(locale, formats);
  }
  return formats;
}

/** Threshold label in the display unit (mmol/L with one decimal), in the active locale. */
export function thresholdLabel(mgdl: number, unit: GlucoseUnit, locale: string): string {
  return formatsFor(locale).threshold[unit].format(toDisplay(mgdl, unit));
}

/** Local times whose labels are the widest kinds: a weekday date (at midnight) and a time. */
const LABEL_SAMPLES = [new Date(2026, 11, 30).getTime(), new Date(2026, 11, 30, 22).getTime()];

/** Width of `text` in CSS px in the axis font. */
function textWidth(u: uPlot, font: string, text: string): number {
  const { ctx } = u;
  ctx.save();
  ctx.font = font;
  const width = ctx.measureText(text).width;
  ctx.restore();
  return width;
}

/** Time-axis labels, left out where a centred label would be cut off at the chart's left or right edge. */
function edgeSafeLabels(u: uPlot, font: string, splits: number[], locale: string): string[] {
  const left = u.bbox.left / pxRatio();
  return splits.map((at) => {
    const text = timeLabel(at, locale);
    const x = left + u.valToPos(at, 'x');
    const half = textWidth(u, font, text) / 2;
    return x - half < 0 || x + half > u.width ? '' : text;
  });
}

/** Time-axis label: the date at local midnight, otherwise the local time. */
export function timeLabel(at: number, locale: string): string {
  const date = new Date(at);
  const formats = formatsFor(locale);
  return date.getHours() === 0 && date.getMinutes() === 0
    ? formats.day.format(date)
    : formats.time.format(date);
}

function tooltipTime(at: number, locale: string): string {
  return formatsFor(locale).tooltip.format(at);
}

const clamp = (value: number, min: number, max: number) => Math.max(min, Math.min(value, max));

/**
 * Where the tooltip goes for the reading at (x, y): beside it, on the right if it fits, else on the left; when
 * neither side fits (a narrow chart), above it, or below if there is no room above. Always inside the host.
 */
export function tooltipPlace(
  x: number,
  y: number,
  size: { width: number; height: number },
  host: { width: number; bottom: number },
): { x: number; y: number } {
  const offset = CHART_SIZES.tooltipOffset;
  const maxX = Math.max(0, host.width - size.width);
  const maxY = Math.max(0, host.bottom - size.height);
  const fitsRight = x + offset + size.width <= host.width;
  if (fitsRight || x - offset - size.width >= 0) {
    return {
      x: fitsRight ? x + offset : x - offset - size.width,
      y: clamp(y - size.height / 2, 0, maxY),
    };
  }
  const above = y - offset - size.height;
  return {
    x: clamp(x - size.width / 2, 0, maxX),
    y: above >= 0 ? above : clamp(y + offset, 0, maxY),
  };
}

/** One reading's tooltip text (value, unit and range word, or the sensor-range words). */
export function readingText(
  reading: ChartReading,
  model: Pick<PlotModel, 'unit' | 'locale' | 'text'>,
  range: GlucoseRange | undefined,
): string | null {
  const parsed = readGlucose(reading.mgdl, model.unit, model.locale);
  switch (parsed.kind) {
    case 'value':
      return `${parsed.text} ${model.text.unit}, ${range ? model.text.range[range] : ''}`.trim();
    case 'below-range':
      return model.text.belowRange;
    case 'above-range':
      return model.text.aboveRange;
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

function line(text: string, className?: string): HTMLParagraphElement {
  const element = document.createElement('p');
  element.textContent = text;
  if (className) {
    element.className = className;
  }
  return element;
}

/**
 * The tooltip card for the reading at `at`, with the treatments within `near` ms of it, as DOM nodes (text via
 * `textContent`, styling via classes). `null` when there is nothing to show.
 */
export function tooltipCard(model: PlotModel, at: number, near: number): HTMLElement | null {
  const reading = model.readingsByAt.get(at);
  const point = model.points.find((candidate) => candidate.at === at);
  const value = reading ? readingText(reading, model, point?.range) : null;
  const treatments = model.treatments.filter((item) => Math.abs(item.at - at) <= near);
  if (!value && treatments.length === 0) {
    return null;
  }
  const card = document.createElement('div');
  card.className = tooltipClasses;
  card.dataset.testid = TOOLTIP_TEST_ID;
  card.append(line(tooltipTime(at, model.locale), tooltipTimeClasses));
  if (value) {
    card.append(line(value, tooltipValueClasses));
  }
  for (const treatment of treatments) {
    for (const text of treatmentLines(treatment, model.text)) {
      card.append(line(text, tooltipNoteClasses));
    }
  }
  return card;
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

function hasMark(treatment: ChartTreatment, mark: TreatmentMark): boolean {
  switch (mark) {
    case 'carbs':
      return treatment.carbs !== undefined;
    case 'insulin':
      return treatment.insulin !== undefined;
    case 'note':
      return Boolean(treatment.notes);
  }
}

/** The visible window of a uPlot. */
export function windowOf(u: uPlot): TimeWindow {
  return { start: u.scales.x?.min ?? 0, end: u.scales.x?.max ?? 0 };
}

/** Whether the readings in the plot's window are drawn as range shapes (each one has room) instead of a line. */
export function marksShown(u: uPlot, model: PlotModel): boolean {
  return showsMarks(countInWindow(model.pointAts, windowOf(u)), u.bbox.width / pxRatio());
}

/** The line's colour: by range (hard stops at the thresholds), or `primary` under forced colours. */
function lineStroke(u: uPlot, { model, theme }: PlotLive): CanvasGradient | string {
  if (theme.forcedColors) {
    return theme.primary;
  }
  return verticalGradient(
    u,
    rangeStops(model.thresholds, Y_MIN_MGDL, model.scaleMax).map((stop) => ({
      offset: stop.offset,
      color: theme.range[stop.range],
    })),
  );
}

/** Target band (a tint, left out under forced colours) and the dashed urgent limits. */
function drawThresholds(u: uPlot, { model, theme }: PlotLive, part: 'band' | 'limits'): void {
  const { thresholds } = model;
  inPlot(u, () => {
    if (part === 'band') {
      if (!theme.forcedColors) {
        fillValueBand(
          u,
          thresholds.bgTargetBottom,
          thresholds.bgTargetTop,
          withAlpha(theme.range['in-range'], CHART_SIZES.bandAlpha),
        );
      }
      return;
    }
    valueLine(u, thresholds.bgLow, theme.range['urgent-low']);
    valueLine(u, thresholds.bgHigh, theme.range['urgent-high']);
  });
}

/** Treatment markers in their lane under the plot area, one row per kind, outside the glucose scale. */
function drawLane(u: uPlot, { model, theme }: PlotLive): void {
  const { ctx, bbox } = u;
  const ratio = pxRatio();
  const top = bbox.top + bbox.height + CHART_SIZES.gap * ratio;
  ctx.save();
  ctx.beginPath();
  ctx.rect(bbox.left, top, bbox.width, CHART_SIZES.laneRow * TREATMENT_MARKS.length * ratio);
  ctx.clip();
  TREATMENT_MARKS.forEach((mark, row) => {
    const y = top + (row + 0.5) * CHART_SIZES.laneRow * ratio;
    for (const treatment of model.treatments) {
      if (hasMark(treatment, mark)) {
        drawMark(
          ctx,
          TREATMENT_MARK_PATHS[mark],
          u.valToPos(treatment.at, 'x', true),
          y,
          treatmentColor(mark, theme),
        );
      }
    }
  });
  ctx.restore();
}

/** Readings as range shapes (marks mode), or only the latest one (line mode), so the newest value has a shape. */
function drawReadings(u: uPlot, { model, theme }: PlotLive, all: boolean): void {
  const { start, end } = windowOf(u);
  const points = all ? model.points : model.points.slice(-1);
  inPlot(u, (ctx) => {
    for (const point of points) {
      if (point.at >= start && point.at <= end) {
        drawMark(
          ctx,
          RANGE_MARK_PATHS[point.range],
          u.valToPos(point.at, 'x', true),
          u.valToPos(point.y, 'y', true),
          theme.range[point.range],
        );
      }
    }
  });
}

/** Height of one line of axis text for the font size. */
function textLine(theme: ChartTheme): number {
  return Math.ceil(theme.fontSize * 1.5);
}

/** Height of the main plot's time axis: labels, plus the treatment lane when there are treatments. */
export function timeAxisSize(theme: ChartTheme, hasTreatments: boolean): number {
  const lane = hasTreatments ? CHART_SIZES.gap + CHART_SIZES.laneRow * TREATMENT_MARKS.length : 0;
  return lane + CHART_SIZES.gap + textLine(theme);
}

export interface PlotOptionsInput {
  live: () => PlotLive;
  width: number;
  height: number;
  view: TimeWindow;
  /** Extra hooks of the component (window reports, tooltip, pulse). */
  hooks: uPlot.Hooks.Arrays;
}

/**
 * The main plot. Fixed at build time: the font (from the chart element's computed style) and whether a
 * treatment lane is drawn. Everything else is read from `live()` when drawing.
 */
export function plotOptions({ live, width, height, view, hooks }: PlotOptionsInput): uPlot.Options {
  const { theme, model } = live();
  const font = `${String(theme.fontSize)}px ${theme.fontFamily}`;
  const hasTreatments = model.treatments.length > 0;
  return {
    width,
    height,
    ms: 1,
    legend: { show: false },
    select: { show: false, left: 0, top: 0, width: 0, height: 0 },
    padding: [CHART_SIZES.insetTop, PLOT_RIGHT, 0, 0],
    cursor: {
      // Drag-select zoom and double-click reset are off: the window changes only through our code.
      drag: { x: false, y: false, setScale: false },
      bind: { dblclick: () => null },
      // uPlot would colour hover points with the series stroke, which is a gradient here.
      points: { show: false },
      y: false,
    },
    scales: {
      x: { time: true, min: view.start, max: view.end },
      y: { range: () => [Y_MIN_MGDL, live().model.scaleMax] },
    },
    axes: [
      {
        stroke: () => live().theme.muted,
        font,
        size: timeAxisSize(theme, hasTreatments),
        gap: hasTreatments
          ? 2 * CHART_SIZES.gap + CHART_SIZES.laneRow * TREATMENT_MARKS.length
          : CHART_SIZES.gap,
        // The widest label (a date) plus a gap, so neighbouring labels never touch, in any locale.
        space: (u) =>
          Math.max(
            ...LABEL_SAMPLES.map((at) => textWidth(u, font, timeLabel(at, live().model.locale))),
          ) +
          2 * theme.fontSize,
        grid: { show: false },
        ticks: { show: false },
        values: (u, splits) => edgeSafeLabels(u, font, splits, live().model.locale),
      },
      {
        stroke: () => live().theme.muted,
        font,
        size: PLOT_LEFT,
        gap: CHART_SIZES.gap,
        grid: { show: false },
        ticks: { show: false },
        splits: () => {
          const { thresholds } = live().model;
          return [
            thresholds.bgLow,
            thresholds.bgTargetBottom,
            thresholds.bgTargetTop,
            thresholds.bgHigh,
          ];
        },
        values: (_u, splits) =>
          splits.map((mgdl) => thresholdLabel(mgdl, live().model.unit, live().model.locale)),
      },
    ],
    series: [
      {},
      {
        spanGaps: false,
        width: CHART_SIZES.line,
        points: { show: false },
        // Hidden while the readings are drawn as shapes.
        stroke: (u) => (marksShown(u, live().model) ? 'transparent' : lineStroke(u, live())),
      },
    ],
    hooks: {
      ...hooks,
      drawClear: [
        (u) => {
          const current = live();
          if (!current.theme.forcedColors) {
            inPlot(u, () => {
              fillTimeBands(
                u,
                current.model.nights,
                withAlpha(current.theme.muted, CHART_SIZES.nightAlpha),
              );
            });
          }
          drawThresholds(u, current, 'band');
        },
        ...(hooks.drawClear ?? []),
      ],
      draw: [
        (u) => {
          const current = live();
          drawThresholds(u, current, 'limits');
          const { now, loaded } = current.model;
          if (now !== undefined && now >= loaded.start && now <= loaded.end) {
            inPlot(u, () => {
              timeLine(u, now, current.theme.onSurface);
            });
          }
          drawReadings(u, current, marksShown(u, current.model));
          if (hasTreatments) {
            drawLane(u, current);
          }
        },
        ...(hooks.draw ?? []),
      ],
    },
  };
}

/** Time-in-range strip under the overview: one coloured run per stretch of readings in the same range. */
function drawStrip(u: uPlot, runs: readonly RangeRun[], theme: ChartTheme): void {
  const { ctx, bbox } = u;
  const ratio = pxRatio();
  const top = bbox.top + bbox.height + ratio;
  for (const run of runs) {
    const left = u.valToPos(run.start, 'x', true);
    const right = u.valToPos(run.end, 'x', true);
    ctx.fillStyle = theme.range[run.range];
    ctx.fillRect(left, top, Math.max(ratio, right - left), CHART_SIZES.strip * ratio);
  }
}

export interface OverviewOptionsInput {
  live: () => PlotLive;
  width: number;
  hooks: uPlot.Hooks.Arrays;
}

/** The overview under the plot: the whole loaded range, range-coloured line, band, limits and strip. */
export function overviewOptions({ live, width, hooks }: OverviewOptionsInput): uPlot.Options {
  const { loaded } = live().model;
  return {
    width,
    height: CHART_SIZES.overview,
    ms: 1,
    legend: { show: false },
    // No uPlot cursor (no hover, no drag-select); the slider's own pointer handlers do everything.
    cursor: {
      show: false,
      drag: { x: false, y: false, setScale: false },
      bind: { dblclick: () => null },
    },
    select: { show: true, over: true, left: 0, top: 0, width: 0, height: 0 },
    padding: [CHART_SIZES.stroke * 2, PLOT_RIGHT, CHART_SIZES.strip + 2, PLOT_LEFT],
    scales: {
      x: { time: true, min: loaded.start, max: loaded.end },
      y: { range: () => [Y_MIN_MGDL, live().model.scaleMax] },
    },
    axes: [{ show: false }, { show: false }],
    series: [
      {},
      {
        spanGaps: false,
        width: CHART_SIZES.stroke,
        points: { show: false },
        stroke: (u) => lineStroke(u, live()),
      },
    ],
    hooks: {
      ...hooks,
      drawClear: [
        (u) => {
          drawThresholds(u, live(), 'band');
        },
      ],
      draw: [
        (u) => {
          const current = live();
          drawThresholds(u, current, 'limits');
          drawStrip(u, current.model.runs, current.theme);
        },
      ],
    },
  };
}
