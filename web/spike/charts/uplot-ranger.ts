// An ECharts-style range slider for uPlot: a small overview chart of all 14 days with a draggable window,
// resize grips on both edges and the outside shaded.
//
// Adapted from uPlot's own demos (demos/zoom-ranger.html and demos/zoom-ranger-grips.html, uPlot 1.6.32): a
// second uPlot over the full range whose `select` box is the window, grips placed inside the select box, and a
// window update that sets the main chart's x scale. Our own code: pointer events instead of mouse events (touch),
// grip hit areas outside the edges, a click outside the window moving it there, clamping in time units, the
// shaded outside, the time-in-range strip and the styling. The demos' drag-to-brush on the overview is left out.
import uPlot from 'uplot';

import { DATA_END, DATA_START, MIN_SPAN, type Series, type TimeWindow } from '../data';
import type { Style } from '../style';
import type { Colors } from '../theme';
import { rangeFill, rangeStroke, tirStrip } from './uplot-paint';

export const RANGER_HEIGHT = 44;
/** Same plot left/right edges as the main chart (y axis 48 px, right padding 16 px). */
export const PLOT_LEFT = 48;
export const PLOT_RIGHT = 16;
/** Below this window width (CSS px) a press on a grip that lands inside the window moves the window. */
const NARROW = 16;

type Part = 'move' | 'left' | 'right';

export interface Ranger {
  /** Show this window (called from the main chart's setScale hook, synchronously). */
  sync: (w: TimeWindow) => void;
  setSize: (width: number) => void;
  destroy: () => void;
}

export function createRanger(
  el: HTMLElement,
  o: {
    xs: number[];
    ys: number[];
    series: Series;
    colors: Colors;
    style: Style;
    width: number;
    get: () => TimeWindow;
    set: (w: TimeWindow) => void;
  },
): Ranger {
  const c = o.colors;
  let onReady: () => void = () => undefined;
  const fancy = o.style === 'fancy';
  const u = new uPlot(
    {
      width: o.width,
      height: RANGER_HEIGHT,
      ms: 1,
      legend: { show: false },
      // No uPlot cursor: no hover, no built-in drag-select (it would hide the window on a click); our own
      // pointer handlers below do everything.
      cursor: { show: false },
      select: { show: true, over: true, left: 0, top: 0, width: 0, height: 0 },
      padding: [4, PLOT_RIGHT, fancy ? 10 : 4, PLOT_LEFT],
      scales: {
        x: { time: true, min: DATA_START, max: DATA_END },
        y: { range: [o.series.yMin, o.series.yMax] },
      },
      axes: [{ show: false }, { show: false }],
      series: [
        {},
        fancy
          ? { stroke: rangeStroke(o.series, c), width: 1, fill: rangeFill(o.series, c, 0.25) }
          : { stroke: c.muted, width: 1, fill: c.band, points: { show: false } },
      ],
      hooks: {
        // uPlot sizes its scales on the first commit (a microtask after the constructor): place the window then.
        ready: [
          () => {
            onReady();
          },
        ],
        // setSize only queues the commit, which rescales the select box itself: re-place it after the commit.
        setSize: [
          () => {
            onReady();
          },
        ],
        draw: fancy
          ? [
              (u) => {
                tirStrip(u, o.series.points, c);
              },
            ]
          : [],
      },
    },
    [o.xs, o.ys],
    el,
  );

  const over = u.over;
  const sel = u.root.querySelector<HTMLElement>('.u-select');
  if (!sel) throw new Error('uPlot select box missing');
  const div = (cls: string, parent: HTMLElement) => {
    const d = document.createElement('div');
    d.className = cls;
    parent.appendChild(d);
    return d;
  };
  const shadeL = div('spike-shade spike-shade-l', over);
  const shadeR = div('spike-shade spike-shade-r', over);
  div('spike-grip spike-grip-l', sel).dataset.part = 'left';
  div('spike-grip spike-grip-r', sel).dataset.part = 'right';
  sel.dataset.part = 'move';

  function sync(w: TimeWindow) {
    const left = u.valToPos(w.start, 'x');
    const right = u.valToPos(w.end, 'x');
    u.setSelect({ left, width: right - left, top: 0, height: over.clientHeight }, false);
    shadeL.style.width = `${String(left)}px`;
    shadeR.style.left = `${String(right)}px`;
  }

  // Dragging: one window update per animation frame, from the window at pointerdown plus the pointer's offset.
  let drag: { part: Part; x0: number; w0: TimeWindow; id: number } | null = null;
  let pending: TimeWindow | null = null;
  let frame = 0;
  const xOf = (e: PointerEvent) => e.clientX - over.getBoundingClientRect().left;
  const msPerPx = () => (DATA_END - DATA_START) / Math.max(1, over.clientWidth);
  const flush = () => {
    frame = 0;
    if (pending) o.set(pending);
    pending = null;
  };
  const request = (w: TimeWindow) => {
    pending = w;
    if (!frame) frame = requestAnimationFrame(flush);
  };
  const moved = (part: Part, w0: TimeWindow, dt: number): TimeWindow => {
    if (part === 'left')
      return {
        start: Math.min(Math.max(DATA_START, w0.start + dt), w0.end - MIN_SPAN),
        end: w0.end,
      };
    if (part === 'right')
      return {
        start: w0.start,
        end: Math.max(Math.min(DATA_END, w0.end + dt), w0.start + MIN_SPAN),
      };
    const span = w0.end - w0.start;
    const start = Math.min(Math.max(DATA_START, w0.start + dt), DATA_END - span);
    return { start, end: start + span };
  };

  const onDown = (e: PointerEvent) => {
    if (e.button !== 0 || drag) return;
    e.preventDefault();
    const x = xOf(e);
    let part =
      (e.target instanceof HTMLElement && (e.target.dataset.part as Part | undefined)) || null;
    let w0 = o.get();
    // Tiny window: the grips cover it, so a press inside it moves it.
    const l = u.valToPos(w0.start, 'x');
    const r = u.valToPos(w0.end, 'x');
    if (part !== 'move' && part !== null && r - l < NARROW && x >= l - 4 && x <= r + 4)
      part = 'move';
    if (part === null) {
      // Outside the window: centre the window there, then keep dragging it.
      const span = w0.end - w0.start;
      w0 = moved('move', w0, u.posToVal(x, 'x') - (w0.start + span / 2));
      o.set(w0);
      part = 'move';
    }
    drag = { part, x0: x, w0, id: e.pointerId };
    over.setPointerCapture(e.pointerId);
  };
  const onMove = (e: PointerEvent) => {
    if (drag?.id !== e.pointerId) return;
    request(moved(drag.part, drag.w0, (xOf(e) - drag.x0) * msPerPx()));
  };
  const onEnd = (e: PointerEvent) => {
    if (drag?.id !== e.pointerId) return;
    drag = null;
    if (frame) cancelAnimationFrame(frame);
    flush();
  };
  over.addEventListener('pointerdown', onDown);
  over.addEventListener('pointermove', onMove);
  over.addEventListener('pointerup', onEnd);
  over.addEventListener('pointercancel', onEnd);
  over.addEventListener('lostpointercapture', onEnd);
  onReady = () => {
    sync(o.get());
  };
  if (u.status === 1) onReady();

  return {
    sync,
    setSize: (width) => {
      u.setSize({ width, height: RANGER_HEIGHT });
    },
    destroy: () => {
      if (frame) cancelAnimationFrame(frame);
      over.removeEventListener('pointerdown', onDown);
      over.removeEventListener('pointermove', onMove);
      over.removeEventListener('pointerup', onEnd);
      over.removeEventListener('pointercancel', onEnd);
      over.removeEventListener('lostpointercapture', onEnd);
      u.destroy();
    },
  };
}
