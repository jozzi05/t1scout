// Zoom and pan on the plot: Ctrl/⌘ + wheel (or a trackpad pinch) zooms around the cursor, a mouse drag or a
// one-finger horizontal swipe pans, two fingers pinch. uPlot has none of these built in (its only zoom is a
// drag-select, which is turned off); this follows its `zoom-wheel` and `zoom-touch` demos, on pointer events
// with pointer capture so mouse, touch and pen share one path. The window maths is in Chart/timeWindow.ts.
import {
  panBy,
  pinchWindow,
  zoomAround,
  type TimeWindow,
  type WindowBounds,
} from '../Chart/timeWindow';

/**
 * Whether the mouse wheel needs Ctrl or ⌘ held to zoom. `true`: a plain wheel scrolls the page and only
 * Ctrl/⌘ + wheel (or a trackpad pinch, which the browser sends as a wheel event with `ctrlKey`) zooms.
 * `false`: every wheel over the plot zooms and the page does not scroll there. Open product question.
 */
export const WHEEL_ZOOM_NEEDS_MODIFIER = true;

/** Zoom step per wheel event (in or out). */
const WHEEL_FACTOR = 1.1;
/** Below this movement (CSS px) a press is a tap or click, so the tooltip still gets it. */
const DRAG_THRESHOLD = 4;
/** Fingers closer than this (CSS px) give no usable pinch ratio. */
const MIN_PINCH_DISTANCE = 10;

export interface GestureTarget {
  /** The window shown now. */
  get: () => TimeWindow;
  /** Shows a window. Called at most once per animation frame. */
  set: (window: TimeWindow) => void;
  bounds: () => WindowBounds;
  /** A drag or pinch started (e.g. stop a running animation). */
  onStart?: () => void;
  /** A drag, pinch or wheel zoom ended: the window to keep. */
  onEnd?: (window: TimeWindow) => void;
}

/**
 * Captures the pointer, so a drag keeps reaching `el` outside it. The browser throws `NotFoundError` /
 * `InvalidStateError` for a pointer that is no longer active (released before this ran); the gesture then
 * works without capture. Anything else is a real error.
 */
export function capturePointer(el: HTMLElement, pointerId: number): void {
  try {
    el.setPointerCapture(pointerId);
  } catch (error) {
    if (
      !(error instanceof DOMException) ||
      (error.name !== 'NotFoundError' && error.name !== 'InvalidStateError')
    ) {
      throw error;
    }
  }
}

interface Pointer {
  x: number;
  startX: number;
}

export interface GestureOptions {
  /** Defaults to `WHEEL_ZOOM_NEEDS_MODIFIER`. */
  wheelNeedsModifier?: boolean;
}

/** Listens on `el` (the plot area) until the returned function is called. */
export function attachGestures(
  el: HTMLElement,
  target: GestureTarget,
  { wheelNeedsModifier = WHEEL_ZOOM_NEEDS_MODIFIER }: GestureOptions = {},
): () => void {
  // Several input events can arrive per frame: keep the newest window and apply it once per frame. `current`
  // reads it, so consecutive events compose.
  let pending: TimeWindow | null = null;
  let frame = 0;
  const current = () => pending ?? target.get();
  const flush = () => {
    frame = 0;
    if (pending) {
      target.set(pending);
    }
    pending = null;
  };
  const request = (window: TimeWindow) => {
    pending = window;
    frame ||= requestAnimationFrame(flush);
  };
  /** Applies what is pending now and reports the final window. */
  const finish = () => {
    cancelAnimationFrame(frame);
    flush();
    target.onEnd?.(target.get());
  };

  const pointers = new Map<number, Pointer>();
  let dragging = false;
  let pinch: { distance: number; mid: number; window: TimeWindow } | null = null;
  let wheelEnd = 0;

  const fraction = (clientX: number) => {
    const box = el.getBoundingClientRect();
    return Math.min(1, Math.max(0, (clientX - box.left) / Math.max(1, box.width)));
  };
  const twoFingers = () => {
    const [a, b] = [...pointers.values()];
    return a && b ? { distance: Math.abs(a.x - b.x), mid: (a.x + b.x) / 2 } : null;
  };

  const onWheel = (event: WheelEvent) => {
    const zooms = !wheelNeedsModifier || event.ctrlKey || event.metaKey;
    if (!zooms || event.deltaY === 0) {
      return;
    }
    event.preventDefault();
    target.onStart?.();
    const factor = event.deltaY > 0 ? WHEEL_FACTOR : 1 / WHEEL_FACTOR;
    request(zoomAround(current(), fraction(event.clientX), factor, target.bounds()));
    // A wheel has no "end" event: the zoom ends when no tick came for a moment.
    clearTimeout(wheelEnd);
    wheelEnd = window.setTimeout(() => {
      wheelEnd = 0;
      finish();
    }, 250);
  };

  const onDown = (event: PointerEvent) => {
    if (event.pointerType === 'mouse' && event.button !== 0) {
      return;
    }
    capturePointer(el, event.pointerId);
    pointers.set(event.pointerId, { x: event.clientX, startX: event.clientX });
    const fingers = twoFingers();
    if (pointers.size === 2 && fingers) {
      target.onStart?.();
      pinch = { ...fingers, window: current() };
    }
  };

  const onMove = (event: PointerEvent) => {
    const pointer = pointers.get(event.pointerId);
    if (!pointer) {
      return;
    }
    const dx = event.clientX - pointer.x;
    pointer.x = event.clientX;
    if (pinch) {
      const fingers = twoFingers();
      if (
        !fingers ||
        fingers.distance < MIN_PINCH_DISTANCE ||
        pinch.distance < MIN_PINCH_DISTANCE
      ) {
        return;
      }
      dragging = true;
      request(
        pinchWindow(
          pinch.window,
          fraction(pinch.mid),
          fraction(fingers.mid),
          fingers.distance / pinch.distance,
          target.bounds(),
        ),
      );
      return;
    }
    if (!dragging && Math.abs(event.clientX - pointer.startX) < DRAG_THRESHOLD) {
      return;
    }
    if (!dragging) {
      dragging = true;
      target.onStart?.();
    }
    const width = Math.max(1, el.getBoundingClientRect().width);
    request(panBy(current(), -dx / width, target.bounds()));
  };

  const onUp = (event: PointerEvent) => {
    if (!pointers.delete(event.pointerId)) {
      return;
    }
    if (pointers.size < 2) {
      pinch = null;
    }
    if (pointers.size === 0 && dragging) {
      dragging = false;
      finish();
    }
  };

  el.addEventListener('wheel', onWheel, { passive: false });
  el.addEventListener('pointerdown', onDown);
  el.addEventListener('pointermove', onMove);
  el.addEventListener('pointerup', onUp);
  el.addEventListener('pointercancel', onUp);
  return () => {
    // Taken down mid-gesture (the plot is rebuilt): end the gesture where it got to, so the caller never waits
    // for an end that would not come.
    if (dragging || wheelEnd) {
      clearTimeout(wheelEnd);
      dragging = false;
      wheelEnd = 0;
      finish();
    }
    cancelAnimationFrame(frame);
    el.removeEventListener('wheel', onWheel);
    el.removeEventListener('pointerdown', onDown);
    el.removeEventListener('pointermove', onMove);
    el.removeEventListener('pointerup', onUp);
    el.removeEventListener('pointercancel', onUp);
  };
}
