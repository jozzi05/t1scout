// A short ease of the visible window for preset and button jumps. uPlot has no animation; this is the #302
// spike's easing (requestAnimationFrame, ease-out cubic).
import type { TimeWindow } from '../Chart/timeWindow';

/** Length of a window transition. */
export const WINDOW_EASE_MS = 250;

/**
 * Moves from `from` to `to` over `ms`, calling `apply` once per frame, and returns a cancel function. With
 * `reducedMotion` (or nothing to move) it applies `to` at once. `onDone` runs after the last step, not on cancel.
 */
export function animateWindow(
  from: TimeWindow,
  to: TimeWindow,
  apply: (window: TimeWindow) => void,
  {
    reducedMotion,
    ms = WINDOW_EASE_MS,
    onDone,
  }: { reducedMotion: boolean; ms?: number; onDone?: () => void },
): () => void {
  if (reducedMotion || (from.start === to.start && from.end === to.end)) {
    apply(to);
    onDone?.();
    return () => undefined;
  }
  let started: number | null = null;
  let frame = 0;
  const step = (now: number) => {
    started ??= now;
    const progress = Math.min(1, (now - started) / ms);
    const eased = 1 - (1 - progress) ** 3;
    apply(
      progress === 1
        ? to
        : {
            start: from.start + (to.start - from.start) * eased,
            end: from.end + (to.end - from.end) * eased,
          },
    );
    if (progress < 1) {
      frame = requestAnimationFrame(step);
    } else {
      onDone?.();
    }
  };
  frame = requestAnimationFrame(step);
  return () => {
    cancelAnimationFrame(frame);
  };
}
