// Pure maths for a visible time window inside a loaded range: no DOM, no chart library. Used by the chart
// gestures, the range slider and the chart buttons. Unit-tested in timeWindow.test.ts.

/** A time window `[start, end)` in epoch ms. */
export interface TimeWindow {
  start: number;
  end: number;
}

/** What a window may be: inside `loaded` and at least `minSpan` long (or the whole range, if shorter). */
export interface WindowBounds {
  loaded: TimeWindow;
  minSpan: number;
}

export function sameWindow(a: TimeWindow, b: TimeWindow): boolean {
  return a.start === b.start && a.end === b.end;
}

/**
 * The window kept inside the bounds. A span outside `[minSpan, loaded span]` is resized around `anchor`
 * (0 = its start, 1 = its end, 0.5 = its centre), then the window is moved inside the loaded range.
 */
export function clampWindow(window: TimeWindow, bounds: WindowBounds, anchor = 0.5): TimeWindow {
  const { loaded, minSpan } = bounds;
  const full = loaded.end - loaded.start;
  const raw = window.end - window.start;
  const span = Math.min(full, Math.max(Math.min(minSpan, full), raw));
  const start = span === raw ? window.start : window.start + anchor * (raw - span);
  const clamped = Math.min(Math.max(start, loaded.start), loaded.end - span);
  return { start: clamped, end: clamped + span };
}

/**
 * Zoom by `factor` (> 1 zooms out) keeping the time at `fraction` of the window (0 = left edge, 1 = right
 * edge) in place, e.g. the time under the cursor.
 */
export function zoomAround(
  window: TimeWindow,
  fraction: number,
  factor: number,
  bounds: WindowBounds,
): TimeWindow {
  const span = window.end - window.start;
  const anchor = window.start + fraction * span;
  const next = span * factor;
  const start = anchor - fraction * next;
  return clampWindow({ start, end: start + next }, bounds, fraction);
}

/** Moves the window by `fraction` of its span (positive = later), keeping its span. */
export function panBy(window: TimeWindow, fraction: number, bounds: WindowBounds): TimeWindow {
  const shift = fraction * (window.end - window.start);
  return clampWindow({ start: window.start + shift, end: window.end + shift }, bounds);
}

/**
 * Two-finger zoom, always computed from the window at the start of the pinch so rounding never accumulates:
 * the time that was at `fromFraction` (the fingers' midpoint then) moves to `toFraction` (their midpoint
 * now), and the span shrinks as the fingers spread (`distanceRatio` = distance now / distance then).
 */
export function pinchWindow(
  start: TimeWindow,
  fromFraction: number,
  toFraction: number,
  distanceRatio: number,
  bounds: WindowBounds,
): TimeWindow {
  const span = start.end - start.start;
  const anchor = start.start + fromFraction * span;
  const next = span / distanceRatio;
  const from = anchor - toFraction * next;
  return clampWindow({ start: from, end: from + next }, bounds, toFraction);
}

/** Which slider part a drag moves. */
export type SliderPart = 'move' | 'start' | 'end';

/**
 * The window after dragging a slider part by `shift` ms from the window at the start of the drag. `start` and
 * `end` move one edge and keep the other (never closer than the minimum span); `move` keeps the span.
 */
export function dragWindow(
  from: TimeWindow,
  part: SliderPart,
  shift: number,
  bounds: WindowBounds,
): TimeWindow {
  const { loaded, minSpan } = bounds;
  if (part === 'start') {
    return {
      start: Math.min(Math.max(loaded.start, from.start + shift), from.end - minSpan),
      end: from.end,
    };
  }
  if (part === 'end') {
    return {
      start: from.start,
      end: Math.max(Math.min(loaded.end, from.end + shift), from.start + minSpan),
    };
  }
  return clampWindow({ start: from.start + shift, end: from.end + shift }, bounds);
}
