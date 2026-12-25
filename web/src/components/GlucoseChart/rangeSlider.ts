// The overview slider: a small uPlot over the whole loaded range whose select box is the visible window, with
// grips to resize it and the outside shaded. uPlot has no range slider; this follows its `zoom-ranger` and
// `zoom-ranger-grips` demos (a second uPlot, its select box as the window, grips inside the box, the window
// applied to the main chart). Our own: pointer events (mouse, touch, pen) with pointer capture, grip hit areas
// mostly outside the edges (24 CSS px, 44 under a coarse pointer), a press outside the window centres it
// there and keeps dragging, a too-narrow window moves instead of resizing, one update per animation frame.
// The demos' drag-to-brush is left out. Window maths: `dragWindow` in Chart/timeWindow.ts.
import uPlot from 'uplot';

import {
  dragWindow,
  type SliderPart,
  type TimeWindow,
  type WindowBounds,
} from '../Chart/timeWindow';
import { capturePointer } from './gestures';

/** Below this window width (CSS px) a press on a grip that lands on the window moves it instead. */
const NARROW_PX = 16;

const overClasses = 'cursor-pointer touch-none';
/** The window: a bordered box (stays visible under forced colours), draggable. */
const windowClasses =
  'pointer-events-auto cursor-grab touch-none rounded-sm border border-primary bg-primary/15 active:cursor-grabbing';
const shadeClasses = 'pointer-events-none absolute inset-y-0 bg-surface opacity-60';
const gripClasses = {
  start:
    'absolute inset-y-0 -left-5 w-6 cursor-ew-resize pointer-coarse:-left-10 pointer-coarse:w-11',
  end: 'absolute inset-y-0 -right-5 w-6 cursor-ew-resize pointer-coarse:-right-10 pointer-coarse:w-11',
} as const;
/** The visible handle, centred on the window edge. */
const handleClasses = {
  start:
    'pointer-events-none absolute inset-y-2 left-4 w-2 rounded-full border border-primary bg-surface-raised shadow-sm pointer-coarse:left-9',
  end: 'pointer-events-none absolute inset-y-2 left-0 w-2 rounded-full border border-primary bg-surface-raised shadow-sm',
} as const;
const leftShadeClasses = 'left-0';
const rightShadeClasses = 'right-0';

export interface RangeSlider {
  /** Shows this window (called from the main plot's `setScale` hook, synchronously). */
  sync: (window: TimeWindow) => void;
  /** New data for the overview, keeping the window. */
  setData: (data: uPlot.AlignedData, loaded: TimeWindow) => void;
  setWidth: (width: number) => void;
  redraw: () => void;
  destroy: () => void;
}

export interface RangeSliderTarget {
  get: () => TimeWindow;
  /** Shows a window. Called at most once per animation frame. */
  set: (window: TimeWindow) => void;
  bounds: () => WindowBounds;
  onStart?: () => void;
  /** The drag ended: the window to keep. */
  onEnd?: (window: TimeWindow) => void;
}

function addClasses(element: HTMLElement, classes: string): void {
  element.classList.add(...classes.split(' '));
}

function div(parent: HTMLElement, classes: string, part?: SliderPart): HTMLDivElement {
  const element = document.createElement('div');
  element.className = classes;
  if (part) {
    element.dataset.part = part;
  }
  parent.append(element);
  return element;
}

export function createRangeSlider(
  el: HTMLElement,
  options: uPlot.Options,
  data: uPlot.AlignedData,
  target: RangeSliderTarget,
): RangeSlider {
  let place: () => void = () => undefined;
  const placeHook = () => {
    place();
  };
  const u = new uPlot(
    {
      ...options,
      hooks: {
        ...options.hooks,
        // uPlot sizes its scales on the first commit, a microtask after construction, and rescales the
        // select box on later commits: place the window after each of them.
        ready: [...(options.hooks?.ready ?? []), placeHook],
        setSize: [...(options.hooks?.setSize ?? []), placeHook],
        setScale: [...(options.hooks?.setScale ?? []), placeHook],
      },
    },
    data,
    el,
  );

  const over = u.over;
  const box = over.querySelector<HTMLElement>('.u-select');
  if (!box) {
    throw new Error('uPlot select box missing');
  }
  addClasses(over, overClasses);
  addClasses(box, windowClasses);
  box.dataset.part = 'move';
  box.dataset.testid = 'glucose-chart-slider-window';
  const shadeStart = div(over, `${shadeClasses} ${leftShadeClasses}`);
  const shadeEnd = div(over, `${shadeClasses} ${rightShadeClasses}`);
  const startGrip = div(box, gripClasses.start, 'start');
  const endGrip = div(box, gripClasses.end, 'end');
  startGrip.dataset.testid = 'glucose-chart-slider-start';
  endGrip.dataset.testid = 'glucose-chart-slider-end';
  div(startGrip, handleClasses.start);
  div(endGrip, handleClasses.end);

  const sync = (window: TimeWindow) => {
    const left = u.valToPos(window.start, 'x');
    const right = u.valToPos(window.end, 'x');
    u.setSelect({ left, width: right - left, top: 0, height: over.clientHeight }, false);
    shadeStart.style.width = `${String(Math.max(0, left))}px`;
    shadeEnd.style.left = `${String(right)}px`;
  };
  place = () => {
    sync(target.get());
  };

  let drag: { part: SliderPart; x: number; from: TimeWindow; id: number } | null = null;
  let pending: TimeWindow | null = null;
  let frame = 0;
  const xOf = (event: PointerEvent) => event.clientX - over.getBoundingClientRect().left;
  const msPerPx = () => {
    const { loaded } = target.bounds();
    return (loaded.end - loaded.start) / Math.max(1, over.clientWidth);
  };
  const flush = () => {
    frame = 0;
    if (pending) {
      target.set(pending);
    }
    pending = null;
  };

  const onDown = (event: PointerEvent) => {
    if (event.button !== 0 || drag) {
      return;
    }
    event.preventDefault();
    target.onStart?.();
    const x = xOf(event);
    const part = event.target instanceof HTMLElement ? event.target.dataset.part : undefined;
    let from = target.get();
    let pressed: SliderPart = part === 'start' || part === 'end' ? part : 'move';
    const left = u.valToPos(from.start, 'x');
    const right = u.valToPos(from.end, 'x');
    // A narrow window is covered by its grips: a press on it moves it.
    if (pressed !== 'move' && right - left < NARROW_PX && x >= left - 4 && x <= right + 4) {
      pressed = 'move';
    }
    if (part === undefined) {
      // Outside the window: centre it there, then keep dragging it.
      from = dragWindow(
        from,
        'move',
        u.posToVal(x, 'x') - (from.start + from.end) / 2,
        target.bounds(),
      );
      target.set(from);
    }
    drag = { part: pressed, x, from, id: event.pointerId };
    capturePointer(over, event.pointerId);
  };
  const onMove = (event: PointerEvent) => {
    if (drag?.id !== event.pointerId) {
      return;
    }
    pending = dragWindow(drag.from, drag.part, (xOf(event) - drag.x) * msPerPx(), target.bounds());
    frame ||= requestAnimationFrame(flush);
  };
  const onEnd = (event: PointerEvent) => {
    if (drag?.id !== event.pointerId) {
      return;
    }
    drag = null;
    cancelAnimationFrame(frame);
    flush();
    target.onEnd?.(target.get());
  };
  over.addEventListener('pointerdown', onDown);
  over.addEventListener('pointermove', onMove);
  over.addEventListener('pointerup', onEnd);
  over.addEventListener('pointercancel', onEnd);

  return {
    sync,
    setData: (next, loaded) => {
      u.setData(next, false);
      u.setScale('x', { min: loaded.start, max: loaded.end });
    },
    setWidth: (width) => {
      u.setSize({ width, height: u.height });
    },
    redraw: () => {
      u.redraw(false);
    },
    destroy: () => {
      // Taken down mid-drag (the plot is rebuilt): end the drag where it got to.
      if (drag) {
        drag = null;
        cancelAnimationFrame(frame);
        flush();
        target.onEnd?.(target.get());
      }
      cancelAnimationFrame(frame);
      over.removeEventListener('pointerdown', onDown);
      over.removeEventListener('pointermove', onMove);
      over.removeEventListener('pointerup', onEnd);
      over.removeEventListener('pointercancel', onEnd);
      u.destroy();
    },
  };
}
