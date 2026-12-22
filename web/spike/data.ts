// Generated fixture data only (deterministic, seeded). No real readings.
import { DEFAULT_THRESHOLDS, toDisplay, type GlucoseUnit } from '../src/glucose/format';

export type Range = 'urgent-low' | 'low' | 'in-range' | 'high' | 'urgent-high';
export interface Point {
  t: number;
  v: number;
  mgdl: number;
  range: Range;
}

/** What every chart gets: all 14 days in the display unit plus the threshold lines and the y range. */
export interface Series {
  points: Point[];
  unit: GlucoseUnit;
  yMin: number;
  yMax: number;
  targetLow: number;
  targetHigh: number;
  low: number;
  high: number;
}

/** Visible time window in ms. */
export interface TimeWindow {
  start: number;
  end: number;
}

export const HOUR = 3_600_000;
export const DATA_END = Date.UTC(2026, 11, 22, 12, 0);
const STEP = 5 * 60 * 1000;
const DAYS = 14;
export const DATA_START = DATA_END - (DAYS * 24 * 60 - 5) * 60 * 1000;
/** Smallest visible span: any closer and a 5-minute grid has only a handful of readings. */
export const MIN_SPAN = 30 * 60 * 1000;
/** Shaped point marks instead of a line when the visible span is this short or shorter. */
export const MARKS_SPAN = 3 * HOUR;

function mulberry32(seed: number) {
  let a = seed;
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** A smooth synthetic glucose curve: a daily wave, meal bumps, a night dip and noise. 4032 readings. */
function generate(): { t: number; mgdl: number }[] {
  const rnd = mulberry32(302);
  const n = (DAYS * 24 * 60) / 5;
  const out: { t: number; mgdl: number }[] = [];
  let noise = 0;
  for (let i = n - 1; i >= 0; i--) {
    const t = DATA_END - i * STEP;
    const h = (t / HOUR) % 24;
    const day = Math.floor(t / 86_400_000);
    const meal = (at: number, size: number) => {
      const d = h - at;
      return d > 0 ? size * (d / 1.2) * Math.exp(1 - d / 1.2) : 0;
    };
    const dayFactor = 0.8 + (0.4 * ((day * 7919) % 5)) / 4;
    noise = 0.85 * noise + (rnd() - 0.5) * 6;
    const mgdl =
      115 +
      dayFactor * (meal(7.5, 95) + meal(12.3, 140) + meal(18.5, 120)) -
      70 * Math.exp(-(((h - 3.5) / 1.3) ** 2)) * dayFactor -
      65 * Math.exp(-(((h - 11.2) / 0.45) ** 2)) +
      noise;
    out.push({ t, mgdl: Math.max(40, Math.min(400, Math.round(mgdl))) });
  }
  return out;
}

const RAW = generate();

function classify(mgdl: number): Range {
  const th = DEFAULT_THRESHOLDS;
  if (mgdl < th.bgLow) return 'urgent-low';
  if (mgdl < th.bgTargetBottom) return 'low';
  if (mgdl <= th.bgTargetTop) return 'in-range';
  if (mgdl <= th.bgHigh) return 'high';
  return 'urgent-high';
}

export function makeSeries(unit: GlucoseUnit): Series {
  const th = DEFAULT_THRESHOLDS;
  const d = (x: number) => toDisplay(x, unit);
  return {
    points: RAW.map(({ t, mgdl }) => ({ t, mgdl, v: d(mgdl), range: classify(mgdl) })),
    unit,
    yMin: d(40),
    yMax: d(350),
    targetLow: d(th.bgTargetBottom),
    targetHigh: d(th.bgTargetTop),
    low: d(th.bgLow),
    high: d(th.bgHigh),
  };
}

/** The latest `hours` of data. */
export function latest(hours: number): TimeWindow {
  return { start: Math.max(DATA_START, DATA_END - hours * HOUR), end: DATA_END };
}

/**
 * Keeps a window inside the data and between MIN_SPAN and the whole range wide, preserving its span when it is
 * panned past an edge. When the span is clamped, the time at `anchor` (0–1 across the window, e.g. under the
 * cursor) stays where it is.
 */
export function clampWindow(w: TimeWindow, anchor = 0.5): TimeWindow {
  const raw = w.end - w.start;
  const span = Math.min(DATA_END - DATA_START, Math.max(MIN_SPAN, raw));
  let start = w.start;
  if (span !== raw) start = w.start + anchor * raw - anchor * span;
  start = Math.min(Math.max(start, DATA_START), DATA_END - span);
  return { start, end: start + span };
}

/** Index of the first point with t >= time (points are sorted). */
export function lowerBound(points: Point[], time: number): number {
  let lo = 0;
  let hi = points.length;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    if ((points[mid]?.t ?? Infinity) < time) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

/** Shape per range (never colour alone): ▼ below target, ● in range, ▲ above target. */
export function shapeOf(r: Range): 'down' | 'circle' | 'up' {
  return r === 'urgent-low' || r === 'low' ? 'down' : r === 'in-range' ? 'circle' : 'up';
}

const timeFmt = new Intl.DateTimeFormat('en-GB', {
  weekday: 'short',
  day: 'numeric',
  month: 'short',
  hour: '2-digit',
  minute: '2-digit',
  timeZone: 'UTC',
});
/** Tooltip time, e.g. "Mon 21 Dec, 14:05" (UTC so screenshots are stable). */
export function tooltipTime(t: number): string {
  return timeFmt.format(t);
}

export function formatValue(v: number, unit: GlucoseUnit): string {
  return `${unit === 'mmol/L' ? v.toFixed(1) : String(v)} ${unit}`;
}

/** Axis label for a tick: a date at midnight or on multi-day spans, otherwise hh:mm. */
export function axisLabel(t: number, span: number): string {
  const d = new Date(t);
  const midnight = d.getUTCHours() === 0 && d.getUTCMinutes() === 0;
  if (span > 2 * 24 * HOUR || midnight)
    return `${String(d.getUTCDate())} ${d.toLocaleString('en-GB', { month: 'short', timeZone: 'UTC' })}`;
  return `${String(d.getUTCHours()).padStart(2, '0')}:${String(d.getUTCMinutes()).padStart(2, '0')}`;
}

/** Nice tick positions for a window (used by uPlot and Recharts; ECharts picks its own). */
export function timeTicks(w: TimeWindow, maxTicks: number): number[] {
  const span = w.end - w.start;
  const steps = [15, 30, 60, 120, 180, 360, 720, 1440, 2880].map((m) => m * 60_000);
  const step = steps.find((s) => span / s <= maxTicks) ?? 2880 * 60_000;
  const out: number[] = [];
  for (let t = Math.ceil(w.start / step) * step; t <= w.end; t += step) out.push(t);
  return out;
}
