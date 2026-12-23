// Shared bits of the two visual styles ("clean" and "fancy") for all three libraries.
import type { GlucoseUnit } from '../src/glucose/format';
import {
  DATA_END,
  DATA_START,
  formatValue,
  HOUR,
  tooltipTime,
  type Point,
  type Range,
  type Series,
  type TimeWindow,
} from './data';

export type Style = 'clean' | 'fancy';

/** Night hours shaded in the fancy style (UTC, like the rest of the page). */
const NIGHT_FROM = 22;
const NIGHT_TO = 6;

/** Night bands [start, end] overlapping the data range. */
export function nightBands(): TimeWindow[] {
  const out: TimeWindow[] = [];
  const day0 = Math.floor(DATA_START / (24 * HOUR)) * 24 * HOUR;
  for (let d = day0 - 24 * HOUR; d < DATA_END; d += 24 * HOUR) {
    const start = Math.max(DATA_START, d + NIGHT_FROM * HOUR);
    const end = Math.min(DATA_END, d + (24 + NIGHT_TO) * HOUR);
    if (end > start) out.push({ start, end });
  }
  return out;
}

/** "Now" in the generated data: the latest reading. */
export const NOW = DATA_END;

/**
 * Hard colour stops for a vertical gradient over the y axis (0 = yMax at the top, 1 = yMin at the bottom), so a
 * line or area is coloured by glucose range: each range gets a band between its thresholds.
 */
export function rangeStops(s: Series): { offset: number; range: Range }[] {
  const pos = (v: number) => Math.min(1, Math.max(0, (s.yMax - v) / (s.yMax - s.yMin)));
  const bands: [Range, number, number][] = [
    ['urgent-high', s.yMax, s.high],
    ['high', s.high, s.targetHigh],
    ['in-range', s.targetHigh, s.targetLow],
    ['low', s.targetLow, s.low],
    ['urgent-low', s.low, s.yMin],
  ];
  return bands.flatMap(([range, top, bottom]) => [
    { offset: pos(top), range },
    { offset: pos(bottom), range },
  ]);
}

/**
 * Alpha of the fading range-coloured area at a stop: fades towards the bottom and is 0 below the target range, so
 * the area under in-range readings never shows the low colours (the fill reaches down to the axis minimum).
 */
export function areaAlpha(offset: number, range: Range, max: number): number {
  return range === 'low' || range === 'urgent-low' ? 0 : max * (1 - offset) + 0.02;
}

export function prefersReducedMotion(): boolean {
  return matchMedia('(prefers-reduced-motion: reduce)').matches;
}

/** Eases the window from `from` to `to` in ~250 ms with requestAnimationFrame; returns a cancel function. */
export function animateWindow(
  from: TimeWindow,
  to: TimeWindow,
  apply: (w: TimeWindow) => void,
  ms = 250,
) {
  if (prefersReducedMotion() || (from.start === to.start && from.end === to.end)) {
    apply(to);
    return () => undefined;
  }
  const t0 = performance.now();
  let frame = 0;
  const step = (now: number) => {
    const k = Math.min(1, (now - t0) / ms);
    const e = 1 - (1 - k) ** 3;
    apply({
      start: from.start + (to.start - from.start) * e,
      end: from.end + (to.end - from.end) * e,
    });
    if (k < 1) frame = requestAnimationFrame(step);
  };
  frame = requestAnimationFrame(step);
  return () => {
    cancelAnimationFrame(frame);
  };
}

// Tooltip content, shared by all libraries. Never colour alone: the range has a shape glyph and a label.
export const RANGE_LABEL: Record<Range, string> = {
  'urgent-low': 'Urgent low',
  low: 'Low',
  'in-range': 'In range',
  high: 'High',
  'urgent-high': 'Urgent high',
};
export const RANGE_GLYPH: Record<Range, string> = {
  'urgent-low': '▼',
  low: '▼',
  'in-range': '●',
  high: '▲',
  'urgent-high': '▲',
};
/** Tailwind classes per range (theme glucose tokens). */
export const RANGE_DOT_CLASSES: Record<Range, string> = {
  'urgent-low': 'text-glucose-urgent-low',
  low: 'text-glucose-low',
  'in-range': 'text-glucose-in-range',
  high: 'text-glucose-high',
  'urgent-high': 'text-glucose-urgent-high',
};

export interface TipModel {
  time: string;
  value: string;
  unit: GlucoseUnit;
  range: Range;
  /** Trend from the previous reading (per 5 min): a → rotated by a Tailwind class (the app font has no ↗ ↘). */
  trend: { label: string; rotate: string };
}

export function tipModel(points: Point[], idx: number, unit: GlucoseUnit): TipModel | null {
  const p = points[idx];
  if (!p) return null;
  const prev = points[idx - 1];
  const d = prev ? p.mgdl - prev.mgdl : 0;
  const trend =
    d >= 15
      ? { label: 'rising fast', rotate: '-rotate-90' }
      : d >= 5
        ? { label: 'rising', rotate: '-rotate-45' }
        : d > -5
          ? { label: 'steady', rotate: '' }
          : d > -15
            ? { label: 'falling', rotate: 'rotate-45' }
            : { label: 'falling fast', rotate: 'rotate-90' };
  const value = formatValue(p.v, unit).replace(` ${unit}`, '');
  return { time: tooltipTime(p.t), value, unit, range: p.range, trend };
}

export const TIP_CARD_CLASSES: Record<Style, string> = {
  clean:
    'rounded-md border border-border bg-surface-raised px-3 py-2 text-sm text-on-surface shadow-md',
  fancy:
    'rounded-lg border border-border/40 bg-surface-raised/70 px-3 py-2 text-sm text-on-surface shadow-lg backdrop-blur-md',
};

const esc = (s: string) => s.replace(/[&<>"']/g, (c) => `&#${String(c.charCodeAt(0))};`);

/** The tooltip as an HTML string (ECharts formatter, uPlot innerHTML): classes only, no style attributes (CSP). */
export function tipHtml(m: TipModel, style: Style): string {
  const pill = `<span class="inline-flex items-center gap-1 rounded-full border border-border/50 px-2 text-sm"><span class="${RANGE_DOT_CLASSES[m.range]}">${RANGE_GLYPH[m.range]}</span>${esc(RANGE_LABEL[m.range])}</span>`;
  if (style === 'clean')
    return `<div class="${TIP_CARD_CLASSES.clean}"><div class="text-muted">${esc(m.time)}</div><div class="flex items-center gap-2"><span class="font-semibold">${esc(m.value)} ${esc(m.unit)}</span>${pill}</div></div>`;
  return `<div class="${TIP_CARD_CLASSES.fancy}"><div class="flex items-baseline gap-1"><span class="text-2xl font-semibold">${esc(m.value)}</span><span class="text-muted">${esc(m.unit)}</span><span class="inline-block text-xl ${m.trend.rotate}" aria-hidden="true">→</span><span class="text-sm text-muted">${esc(m.trend.label)}</span></div><div class="flex items-center gap-2"><span class="text-muted">${esc(m.time)}</span>${pill}</div></div>`;
}
