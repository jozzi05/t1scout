// Library-agnostic zoom/pan input for charts without it built in (uPlot, Recharts 3.11.3): mouse-wheel zoom around
// the cursor, drag pan (mouse or one finger) and two-finger pinch zoom. Adapted from the approach of uPlot's
// zoom-wheel and zoom-touch examples. The element needs `touch-action: none` so the browser doesn't scroll.
import { clampWindow, type TimeWindow } from './data';

export interface GestureTarget {
  /** Plot area inside the element, in CSS px (x offset from the element's left edge and width). */
  plot: () => { left: number; width: number };
  get: () => TimeWindow;
  set: (w: TimeWindow) => void;
  /** Presses that start here are left to the library (e.g. Recharts' Brush). */
  ignore?: (target: EventTarget | null) => boolean;
}

/** Below this movement (CSS px) a press is a tap/click, so the library's own tooltip handling keeps working. */
const DRAG_THRESHOLD = 4;

export function attachGestures(el: HTMLElement, t: GestureTarget): () => void {
  // Several input events can arrive per frame; apply only the last window once per frame (ECharts/zrender also
  // redraws at most once per frame), and read the pending window so consecutive events compose.
  let pending: TimeWindow | null = null;
  let frame = 0;
  const target: GestureTarget = {
    plot: t.plot,
    get: () => pending ?? t.get(),
    set: (w) => {
      pending = w;
      frame ||= requestAnimationFrame(() => {
        frame = 0;
        if (pending) t.set(pending);
        pending = null;
      });
    },
  };
  const pointers = new Map<number, { x: number; startX: number }>();
  let dragging = false;
  let pinch: { dist: number; mid: number; w: TimeWindow } | null = null;

  const fraction = (clientX: number) => {
    const { left, width } = target.plot();
    const x = clientX - el.getBoundingClientRect().left - left;
    return { f: Math.min(1, Math.max(0, x / width)), width };
  };

  /** Zoom by `factor` (> 1 zooms out) keeping the time under `clientX` fixed. */
  const zoomAt = (w: TimeWindow, clientX: number, factor: number) => {
    const { f } = fraction(clientX);
    const span = w.end - w.start;
    const anchor = w.start + f * span;
    const next = span * factor;
    target.set(clampWindow({ start: anchor - f * next, end: anchor - f * next + next }, f));
  };

  const onWheel = (e: WheelEvent) => {
    e.preventDefault();
    if (e.deltaY === 0) return;
    // 1.1× per wheel event, the same step as ECharts' inside dataZoom, so the zoom scenario does equal work.
    zoomAt(target.get(), e.clientX, e.deltaY > 0 ? 1.1 : 1 / 1.1);
  };

  const pinchState = () => {
    const [a, b] = [...pointers.values()];
    if (!a || !b) return null;
    return { dist: Math.abs(a.x - b.x), mid: (a.x + b.x) / 2 };
  };

  const onDown = (e: PointerEvent) => {
    if (e.pointerType === 'mouse' && e.button !== 0) return;
    if (t.ignore?.(e.target)) return;
    el.setPointerCapture(e.pointerId);
    pointers.set(e.pointerId, { x: e.clientX, startX: e.clientX });
    if (pointers.size === 2) {
      const s = pinchState();
      if (s) pinch = { ...s, w: target.get() };
    }
  };

  const onMove = (e: PointerEvent) => {
    const p = pointers.get(e.pointerId);
    if (!p) return;
    const dx = e.clientX - p.x;
    p.x = e.clientX;
    if (pointers.size >= 2 && pinch) {
      const s = pinchState();
      if (!s || s.dist < 10 || pinch.dist < 10) return;
      // Zoom the window the pinch started with, so rounding doesn't accumulate: the time that was under the
      // starting midpoint stays under the current midpoint (so moving both fingers also pans).
      const span = pinch.w.end - pinch.w.start;
      const anchor = pinch.w.start + fraction(pinch.mid).f * span;
      const next = span * (pinch.dist / s.dist);
      const start = anchor - fraction(s.mid).f * next;
      target.set(clampWindow({ start, end: start + next }, fraction(s.mid).f));
      dragging = true;
      return;
    }
    if (!dragging && Math.abs(e.clientX - p.startX) < DRAG_THRESHOLD) return;
    dragging = true;
    const w = target.get();
    const { width } = fraction(e.clientX);
    const dt = (-dx / width) * (w.end - w.start);
    target.set(clampWindow({ start: w.start + dt, end: w.end + dt }));
  };

  const onUp = (e: PointerEvent) => {
    pointers.delete(e.pointerId);
    if (pointers.size < 2) pinch = null;
    if (pointers.size === 0) dragging = false;
  };

  el.addEventListener('wheel', onWheel, { passive: false });
  el.addEventListener('pointerdown', onDown);
  el.addEventListener('pointermove', onMove);
  el.addEventListener('pointerup', onUp);
  el.addEventListener('pointercancel', onUp);
  return () => {
    cancelAnimationFrame(frame);
    el.removeEventListener('wheel', onWheel);
    el.removeEventListener('pointerdown', onDown);
    el.removeEventListener('pointermove', onMove);
    el.removeEventListener('pointerup', onUp);
    el.removeEventListener('pointercancel', onUp);
  };
}
