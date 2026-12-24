// Pure data preparation for `GlucoseChart`: no React, no ECharts. Unit-tested in model.test.ts.
import {
  classifyGlucose,
  readGlucose,
  type GlucoseRange,
  type GlucoseUnit,
  type Thresholds,
} from '../../glucose/format';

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

/** A time window `[start, end)` in epoch ms. */
export interface TimeWindow {
  start: number;
  end: number;
}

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

/** One `datazoom` event or action payload: percentages (gestures, slider) or values (actions). */
export interface ZoomPayload {
  start?: number;
  end?: number;
  startValue?: number;
  endValue?: number;
  batch?: ZoomPayload[];
}

/**
 * The visible window after a zoom. ECharts reports gestures and slider drags as percentages of the axis
 * extent (the loaded range here, as the axis min/max are fixed) and actions as values.
 */
export function windowFromZoom(
  payload: ZoomPayload,
  loaded: TimeWindow,
  previous: TimeWindow,
): TimeWindow {
  const zoom = payload.batch?.[0] ?? payload;
  if (zoom.startValue !== undefined && zoom.endValue !== undefined) {
    return { start: zoom.startValue, end: zoom.endValue };
  }
  if (zoom.start !== undefined && zoom.end !== undefined) {
    const span = loaded.end - loaded.start;
    return {
      start: Math.round(loaded.start + (zoom.start / 100) * span),
      end: Math.round(loaded.start + (zoom.end / 100) * span),
    };
  }
  return previous;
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

/** `[time, mg/dL]` pairs with a `null` value inserted where a step exceeds `limit` (ECharts breaks the line there). */
export function lineData(points: readonly PlotPoint[], limit: number): [number, number | null][] {
  const data: [number, number | null][] = [];
  let previous: PlotPoint | undefined;
  for (const point of points) {
    if (previous && point.at - previous.at > limit) {
      data.push([previous.at + 1, null]);
    }
    data.push([point.at, point.y]);
    previous = point;
  }
  return data;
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
