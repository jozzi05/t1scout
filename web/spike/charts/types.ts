import type { Series, TimeWindow } from '../data';
import type { Style } from '../style';
import type { Colors } from '../theme';

/** A window the page asks for (preset or reset); `seq` changes on every click, even for the same window. */
export interface WindowRequest extends TimeWindow {
  seq: number;
}

export interface ChartProps {
  series: Series;
  /** `var(--color-…)` references (SVG renderers). */
  colors: Colors;
  /** Concrete rgba() colours (canvas renderers). */
  resolved: Colors;
  request: WindowRequest;
  /** Visible window after every zoom/pan, for the readout. Called at most once per frame. */
  onWindowChange: (w: TimeWindow) => void;
  width: number;
  height: number;
  /** "clean" (measured baseline) or "fancy" (?style=fancy). */
  style: Style;
}

/** Calls `fn` with the latest value at most once per animation frame. */
export function perFrame<T>(fn: (v: T) => void): (v: T) => void {
  let pending: { v: T } | null = null;
  return (v) => {
    if (!pending) {
      requestAnimationFrame(() => {
        if (pending) fn(pending.v);
        pending = null;
      });
    }
    pending = { v };
  };
}
