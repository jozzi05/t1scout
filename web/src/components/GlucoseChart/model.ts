// Pure data preparation for `GlucoseChart`: no React, no chart library. Unit-tested in model.test.ts.
import {
  classifyGlucose,
  readGlucose,
  type GlucoseRange,
  type GlucoseUnit,
  type Thresholds,
} from '../../glucose/format';
import type { TimeWindow } from '../Chart/timeWindow';

export type { TimeWindow } from '../Chart/timeWindow';

/** A sensor (SGV) reading. */
export interface ChartReading {
  id: string;
  /** Epoch ms. */
  at: number;
  /** mg/dL as stored. `null` is a missing sample. */
  mgdl: number | null;
  /** Nightscout trend direction. */
  direction?: string | null;
}

export interface ChartTreatment {
  id: string;
  /** Epoch ms. */
  at: number;
  /** Grams. */
  carbs?: number;
  /** Units. */
  insulin?: number;
  /** User text, rendered as text only. */
  notes?: string;
}

/** The glucose ranges from lowest to highest. */
export const RANGES: readonly GlucoseRange[] = [
  'urgent-low',
  'low',
  'in-range',
  'high',
  'urgent-high',
];

/** Translation key of each range (`glucose.range.<key>`). */
export const RANGE_KEYS: Record<
  GlucoseRange,
  'urgentLow' | 'low' | 'inRange' | 'high' | 'urgentHigh'
> = {
  'urgent-low': 'urgentLow',
  low: 'low',
  'in-range': 'inRange',
  high: 'high',
  'urgent-high': 'urgentHigh',
};

export const MINUTE_MS = 60_000;
export const HOUR_MS = 60 * MINUTE_MS;
export const DAY_MS = 24 * HOUR_MS;

/** Smallest window a zoom can reach. */
export const MIN_SPAN_MS = 30 * MINUTE_MS;

/** Drawn size of a reading mark (CSS px): at least 10 px (data graphics rule), 12 for the outlines. */
export const MARK_PX = 12;

export type PresetId = '3h' | '24h' | '14d';

export const PRESETS: readonly { id: PresetId; span: number }[] = [
  { id: '3h', span: 3 * HOUR_MS },
  { id: '24h', span: DAY_MS },
  { id: '14d', span: 14 * DAY_MS },
];

/** Glucose scale of the main plot, mg/dL (the sensor range). */
export const Y_MIN_MGDL = 40;
export const Y_MAX_MGDL = 400;

export function isInWindow(at: number, { start, end }: TimeWindow): boolean {
  return at >= start && at < end;
}

/** Items inside `[start, end)`, sorted ascending by time (a copy; duplicates kept). */
export function sortedInWindow<T extends { at: number }>(
  items: readonly T[],
  window: TimeWindow,
): T[] {
  return items.filter((item) => isInWindow(item.at, window)).sort((a, b) => a.at - b.at);
}

/** Presets that fit in the loaded range. */
export function availablePresets(loaded: TimeWindow): PresetId[] {
  const span = loaded.end - loaded.start;
  return PRESETS.filter((preset) => preset.span <= span).map((preset) => preset.id);
}

/** The last `span` of the loaded range, never before its start. */
export function windowEndingAt(span: number, loaded: TimeWindow): TimeWindow {
  return { start: Math.max(loaded.start, loaded.end - span), end: loaded.end };
}

export function presetSpan(id: PresetId): number {
  return PRESETS.find((preset) => preset.id === id)?.span ?? DAY_MS;
}

/** Index of the first `at` that is >= `value` in an ascending list. */
function lowerBound(ats: readonly number[], value: number): number {
  let low = 0;
  let high = ats.length;
  while (low < high) {
    const mid = (low + high) >>> 1;
    if ((ats[mid] ?? 0) < value) {
      low = mid + 1;
    } else {
      high = mid;
    }
  }
  return low;
}

/** How many of the ascending times lie in the window. */
export function countInWindow(ats: readonly number[], window: TimeWindow): number {
  return lowerBound(ats, window.end) - lowerBound(ats, window.start);
}

/** Marks only when each one gets at least its own size along the plot width; otherwise the line. */
export function showsMarks(visibleCount: number, plotWidthPx: number): boolean {
  return visibleCount > 0 && visibleCount * MARK_PX <= plotWidthPx;
}

/**
 * The longest step between consecutive readings that still counts as continuous: 2.5 × the median
 * interval, so 5-minute and 1-minute series both break at missed readings. `Infinity` with fewer than two.
 */
export function gapLimit(ats: readonly number[]): number {
  const steps: number[] = [];
  for (let i = 1; i < ats.length; i += 1) {
    const step = (ats[i] ?? 0) - (ats[i - 1] ?? 0);
    if (step > 0) {
      steps.push(step);
    }
  }
  if (steps.length === 0) {
    return Number.POSITIVE_INFINITY;
  }
  steps.sort((a, b) => a - b);
  const median = steps[Math.floor(steps.length / 2)] ?? 0;
  return median * 2.5;
}

/** A reading that has a place on the glucose scale. */
export interface PlotPoint {
  id: string;
  at: number;
  /** mg/dL on the plot: the value, or the scale edge for below/above sensor range. */
  y: number;
  range: GlucoseRange;
}

/**
 * Readings that can be drawn: values, and below/above sensor range on the 40/400 edge (as the urgent
 * ranges). Sensor errors and missing samples are not drawn. Input sorted ascending.
 */
export function plotPoints(
  readings: readonly ChartReading[],
  unit: GlucoseUnit,
  thresholds: Thresholds,
): PlotPoint[] {
  const points: PlotPoint[] = [];
  for (const reading of readings) {
    const parsed = readGlucose(reading.mgdl, unit);
    if (parsed.kind === 'value') {
      points.push({
        id: reading.id,
        at: reading.at,
        y: parsed.mgdl,
        range: classifyGlucose(parsed.mgdl, unit, thresholds),
      });
    } else if (parsed.kind === 'below-range') {
      points.push({ id: reading.id, at: reading.at, y: Y_MIN_MGDL, range: 'urgent-low' });
    } else if (parsed.kind === 'above-range') {
      points.push({ id: reading.id, at: reading.at, y: Y_MAX_MGDL, range: 'urgent-high' });
    }
  }
  return points;
}

/**
 * The line as uPlot data: times and mg/dL values, with a `null` value right after the last reading before
 * each step longer than `limit`, so the line breaks there instead of bridging missing readings.
 */
export function lineData(
  points: readonly PlotPoint[],
  limit: number,
): [number[], (number | null)[]] {
  const xs: number[] = [];
  const ys: (number | null)[] = [];
  let previous: PlotPoint | undefined;
  for (const point of points) {
    if (previous && point.at - previous.at > limit) {
      xs.push(previous.at + 1);
      ys.push(null);
    }
    xs.push(point.at);
    ys.push(point.y);
    previous = point;
  }
  return [xs, ys];
}

/** A stretch of consecutive readings in the same range, for the time-in-range strip. */
export interface RangeRun {
  start: number;
  end: number;
  range: GlucoseRange;
}

/**
 * Consecutive readings in the same range merged into runs. Each run reaches to the next reading, so the
 * strip has no holes, except across a gap (a step over `limit`), where the run ends at its last reading.
 */
export function rangeRuns(points: readonly PlotPoint[], limit: number): RangeRun[] {
  const runs: RangeRun[] = [];
  let current: RangeRun | undefined;
  for (const point of points) {
    if (current && point.at - current.end <= limit) {
      if (point.range === current.range) {
        current.end = point.at;
        continue;
      }
      current.end = point.at;
    }
    current = { start: point.at, end: point.at, range: point.range };
    runs.push(current);
  }
  return runs;
}

/** A window of the same span moved inside the loaded range. */
function clampInto(start: number, span: number, loaded: TimeWindow): TimeWindow {
  const fullSpan = loaded.end - loaded.start;
  const width = Math.min(span, fullSpan);
  const clampedStart = Math.min(Math.max(start, loaded.start), loaded.end - width);
  return { start: clampedStart, end: clampedStart + width };
}

/** Earlier (`-1`) or later (`1`) by half the window's span, kept inside the loaded range. */
export function shiftWindow(window: TimeWindow, direction: -1 | 1, loaded: TimeWindow): TimeWindow {
  const span = window.end - window.start;
  return clampInto(window.start + (direction * span) / 2, span, loaded);
}

/** Zoom in (half the span) or out (double), around the centre, between `MIN_SPAN_MS` and the loaded range. */
export function zoomWindow(
  window: TimeWindow,
  direction: 'in' | 'out',
  loaded: TimeWindow,
): TimeWindow {
  const span = window.end - window.start;
  const next = Math.max(MIN_SPAN_MS, direction === 'in' ? span / 2 : span * 2);
  const centre = window.start + span / 2;
  return clampInto(Math.round(centre - next / 2), Math.round(next), loaded);
}

/** Which move and zoom buttons can act on the window. */
export function windowLimits(window: TimeWindow, loaded: TimeWindow) {
  const span = window.end - window.start;
  return {
    atStart: window.start <= loaded.start,
    atEnd: window.end >= loaded.end,
    atMinSpan: span <= MIN_SPAN_MS,
    showsAll: window.start <= loaded.start && window.end >= loaded.end,
  };
}

/** Top of the glucose scale: room above the highest reading and the urgent-high limit, at most the sensor range. */
export function glucoseScaleMax(points: readonly PlotPoint[], bgHigh: number): number {
  const highest = points.reduce((max, point) => Math.max(max, point.y), bgHigh);
  return Math.min(Y_MAX_MGDL, Math.ceil((highest + 20) / 20) * 20);
}

/**
 * The window after the loaded range moves (new readings arrive, the caller pages back): same span, clamped
 * into the new range. A window that showed the latest readings keeps following the end.
 */
export function carryWindow(view: TimeWindow, previous: TimeWindow, next: TimeWindow): TimeWindow {
  const span = view.end - view.start;
  const followsEnd = view.end >= previous.end;
  return clampInto(followsEnd ? next.end - span : view.start, span, next);
}

/** Night hours shaded on the plot, local time. */
export const NIGHT_FROM_HOUR = 22;
export const NIGHT_TO_HOUR = 6;

/** Night stretches (local 22:00–06:00) that overlap the loaded range, clipped to it. */
export function nightBands(loaded: TimeWindow): TimeWindow[] {
  const bands: TimeWindow[] = [];
  const day = new Date(loaded.start);
  day.setHours(0, 0, 0, 0);
  day.setDate(day.getDate() - 1);
  while (day.getTime() < loaded.end) {
    const from = new Date(day);
    from.setHours(NIGHT_FROM_HOUR);
    const to = new Date(day);
    to.setDate(to.getDate() + 1);
    to.setHours(NIGHT_TO_HOUR);
    const start = Math.max(loaded.start, from.getTime());
    const end = Math.min(loaded.end, to.getTime());
    if (end > start) {
      bands.push({ start, end });
    }
    day.setDate(day.getDate() + 1);
  }
  return bands;
}

/** A hard colour stop of the range-coloured line: `offset` 0 is the top of the scale, 1 the bottom. */
export interface RangeStop {
  offset: number;
  range: GlucoseRange;
}

/**
 * Colour stops for a vertical gradient over the glucose scale `[yMin, yMax]` (mg/dL), two per range (its top
 * and bottom), so a line stroked with it takes each range's colour between the thresholds.
 */
export function rangeStops(thresholds: Thresholds, yMin: number, yMax: number): RangeStop[] {
  const at = (mgdl: number) => Math.min(1, Math.max(0, (yMax - mgdl) / (yMax - yMin)));
  const bands: [GlucoseRange, number, number][] = [
    ['urgent-high', yMax, thresholds.bgHigh],
    ['high', thresholds.bgHigh, thresholds.bgTargetTop],
    ['in-range', thresholds.bgTargetTop, thresholds.bgTargetBottom],
    ['low', thresholds.bgTargetBottom, thresholds.bgLow],
    ['urgent-low', thresholds.bgLow, yMin],
  ];
  return bands.flatMap(([range, top, bottom]) => [
    { offset: at(top), range },
    { offset: at(bottom), range },
  ]);
}
