// The only module that imports uPlot at runtime. Loaded lazily through LazyGlucosePlot.tsx, so uPlot (and its
// stylesheet) stay out of the entry chunk.
import './uplot.css';

import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import uPlot from 'uplot';

import {
  CHART_SIZES,
  hostFontSize,
  resolveChartTheme,
  subscribeThemeChanges,
  type ChartTheme,
} from '../Chart/theme';
import { sameWindow, type TimeWindow, type WindowBounds } from '../Chart/timeWindow';
import { animateWindow } from './animateWindow';
import { attachGestures } from './gestures';
import { MIN_SPAN_MS } from './model';
import {
  overviewOptions,
  plotOptions,
  tooltipCard,
  tooltipPlace,
  windowOf,
  type PlotLive,
  type PlotModel,
} from './plotOptions';
import { createRangeSlider, type RangeSlider } from './rangeSlider';

/** A window asked for by the parent; a new `seq` applies it even when the window is the same. */
export interface WindowRequest {
  window: TimeWindow;
  seq: number;
  /** Ease to it (buttons and presets); otherwise jump (a reset or a moved loaded range). */
  ease: boolean;
}

export interface GlucosePlotProps {
  model: PlotModel;
  request: WindowRequest;
  /** The caller marks the newest reading stale: no pulse. */
  isStale: boolean;
  /** The visible window while a gesture or slider drag moves it (at most once per frame). */
  onWindowChange: (window: TimeWindow) => void;
  /** A gesture or slider drag ended on this window. */
  onWindowCommit: (window: TimeWindow) => void;
  surfaceTestId: string;
}

const hostClasses = 'relative flex size-full flex-col gap-2 font-body text-sm';
const unitClasses = 'h-5 text-muted';
const plotClasses = 'min-h-0 flex-1 touch-pan-y';
/** Clipped sideways: a coarse-pointer grip at the right end would reach past the chart. */
const overviewClasses = 'h-11 shrink-0 overflow-x-clip';
const cursorLineClasses = 'border-muted';
const tooltipHostClasses = 'pointer-events-none absolute top-0 left-0 z-10 max-w-full';
/** The hovered reading: a ring on the line. */
const hoverRingClasses =
  'pointer-events-none absolute top-0 left-0 -mt-2 -ml-2 size-4 rounded-full border-2 border-on-surface bg-surface/40';
/** Holds the new-reading pulse; moved with CSSOM, so the ring's own transform can animate. */
const pulseHostClasses = 'pointer-events-none absolute top-0 left-0 forced-colors:hidden';
const pulseRingClasses = 'block -mt-3 -ml-3 size-6 rounded-full bg-current opacity-0';
const pulseActiveClasses = 'motion-safe:animate-ping-3';

const rangeTextClasses = {
  'urgent-low': 'text-glucose-urgent-low',
  low: 'text-glucose-low',
  'in-range': 'text-glucose-in-range',
  high: 'text-glucose-high',
  'urgent-high': 'text-glucose-urgent-high',
} as const;

/** Where the plot area's top left corner is inside the host (the over layer sits in uPlot's wrapper). */
function plotOrigin(u: uPlot): { x: number; y: number } {
  const wrap = u.over.offsetParent;
  const x = u.over.offsetLeft + (wrap instanceof HTMLElement ? wrap.offsetLeft : 0);
  const y = u.over.offsetTop + (wrap instanceof HTMLElement ? wrap.offsetTop : 0);
  return { x, y };
}

/** Sets a window from our own code: committed at once (uPlot would otherwise commit in a microtask). */
function setWindowNow(u: uPlot, window: TimeWindow): void {
  u.batch(() => {
    u.setScale('x', { min: window.start, max: window.end });
  });
}

function moveTo(element: HTMLElement, x: number, y: number): void {
  element.style.transform = `translate(${String(Math.round(x))}px, ${String(Math.round(y))}px)`;
}

/**
 * The uPlot glucose plot and its overview slider. Created once per font and treatment-lane layout; new data
 * goes in with `setData(data, false)` and the window is re-applied with `setScale`, colours with a redraw.
 * Wheel (with Ctrl/⌘), drag, pinch and the slider move the window; the parent hears every frame through
 * `onWindowChange` and each finished gesture once through `onWindowCommit`. Window changes asked for by the
 * parent (`request`) ease over 250 ms, at once under reduced motion, and are not reported back.
 */
export default function GlucosePlot({
  model,
  request,
  isStale,
  onWindowChange,
  onWindowCommit,
  surfaceTestId,
}: GlucosePlotProps) {
  const hostRef = useRef<HTMLDivElement>(null);
  const plotRef = useRef<HTMLDivElement>(null);
  const overviewRef = useRef<HTMLDivElement>(null);
  const tooltipRef = useRef<HTMLDivElement>(null);
  const hoverRef = useRef<HTMLSpanElement>(null);
  const pulseRef = useRef<HTMLDivElement>(null);
  const ringRef = useRef<HTMLSpanElement>(null);

  const [theme, setTheme] = useState<ChartTheme | null>(null);
  const live = useRef<PlotLive | null>(null);
  const callbacks = useRef({ onWindowChange, onWindowCommit });
  /** The window shown now (kept across rebuilds). */
  const windowRef = useRef(request.window);
  const plot = useRef<uPlot | null>(null);
  const slider = useRef<RangeSlider | null>(null);
  /** Stops a running window transition. */
  const cancelEase = useRef<() => void>(() => undefined);
  /** True while our own code sets the window: not reported to the parent. */
  const programmatic = useRef(false);

  useLayoutEffect(() => {
    callbacks.current = { onWindowChange, onWindowCommit };
    if (theme) {
      live.current = { model, theme };
    }
  });

  // Theme tokens: on mount and when the scheme, contrast, forced colours, motion or font size change.
  useLayoutEffect(() => {
    const host = hostRef.current;
    if (!host) {
      return;
    }
    const resolve = () => {
      setTheme(resolveChartTheme(host));
    };
    resolve();
    return subscribeThemeChanges(resolve);
  }, []);

  const font = theme ? `${String(theme.fontSize)}px ${theme.fontFamily}` : '';
  const hasTreatments = model.treatments.length > 0;

  // Build: once per font and lane layout.
  useEffect(() => {
    const host = hostRef.current;
    const plotEl = plotRef.current;
    const overviewEl = overviewRef.current;
    const tooltip = tooltipRef.current;
    const hover = hoverRef.current;
    const pulse = pulseRef.current;
    if (!font || !host || !plotEl || !overviewEl || !tooltip || !hover || !pulse || !live.current) {
      return;
    }
    const current = () => {
      if (!live.current) {
        throw new Error('plot used before its theme');
      }
      return live.current;
    };
    const bounds = (): WindowBounds => ({ loaded: current().model.loaded, minSpan: MIN_SPAN_MS });

    // Tooltip (WCAG 1.4.13): shown on hover or tap, hidden by Escape, a press outside the chart, or leaving.
    let tipAt: number | null = null;
    let dismissedAt: number | null = null;
    let tipSize = { width: 0, height: 0 };
    const hideTip = () => {
      tooltip.hidden = true;
      hover.hidden = true;
      dismissedAt = tipAt;
    };
    const placeLatest = (u: uPlot) => {
      const latest = current().model.points.at(-1);
      const { start, end } = windowOf(u);
      pulse.hidden = !latest || latest.at < start || latest.at > end;
      if (latest && !pulse.hidden) {
        const origin = plotOrigin(u);
        moveTo(pulse, u.valToPos(latest.at, 'x') + origin.x, u.valToPos(latest.y, 'y') + origin.y);
        pulse.className = `${pulseHostClasses} ${rangeTextClasses[latest.range]}`;
      }
    };

    const onCursor = (u: uPlot) => {
      const { model: now } = current();
      const [xs, ys] = now.data;
      let idx = u.cursor.idx;
      if (idx != null && ys[idx] == null && idx > 0) {
        idx -= 1;
      }
      const at = idx == null || (u.cursor.left ?? -1) < 0 ? null : xs[idx];
      const y = idx == null ? null : ys[idx];
      if (at == null || y == null) {
        tooltip.hidden = true;
        hover.hidden = true;
        tipAt = null;
        dismissedAt = null;
        return;
      }
      if (at === dismissedAt) {
        return;
      }
      dismissedAt = null;
      if (at !== tipAt) {
        tipAt = at;
        const span = windowOf(u);
        const near = ((span.end - span.start) / Math.max(1, u.over.clientWidth)) * CHART_SIZES.mark;
        const card = tooltipCard(now, at, near);
        if (card) {
          tooltip.replaceChildren(card);
        }
        tooltip.hidden = !card;
        tipSize = { width: tooltip.offsetWidth, height: tooltip.offsetHeight };
      }
      const origin = plotOrigin(u);
      const x = u.valToPos(at, 'x') + origin.x;
      const top = u.valToPos(y, 'y') + origin.y;
      hover.hidden = false;
      moveTo(hover, x, top);
      const place = tooltipPlace(x, top, tipSize, {
        width: host.clientWidth,
        bottom: origin.y + u.over.clientHeight,
      });
      moveTo(tooltip, place.x, place.y);
    };

    const width = Math.max(1, plotEl.clientWidth);
    const u = new uPlot(
      plotOptions({
        live: current,
        width,
        height: Math.max(1, plotEl.clientHeight),
        view: windowRef.current,
        hooks: {
          setScale: [
            (self, key) => {
              if (key !== 'x') {
                return;
              }
              windowRef.current = windowOf(self);
              // Synchronously, so the slider never lags a frame behind the plot.
              slider.current?.sync(windowRef.current);
              if (!programmatic.current) {
                callbacks.current.onWindowChange(windowRef.current);
              }
            },
          ],
          setCursor: [onCursor],
          draw: [placeLatest],
        },
      }),
      current().model.data,
      plotEl,
    );
    plot.current = u;
    // The surface test id marks a plot that is set up.
    plotEl.dataset.testid = surfaceTestId;
    u.root.querySelector('.u-cursor-x')?.classList.add(cursorLineClasses);

    // User input (gestures, slider) stops a running transition and is reported.
    const setWindow = (next: TimeWindow) => {
      cancelEase.current();
      setWindowNow(u, next);
    };
    const commit = (window: TimeWindow) => {
      callbacks.current.onWindowCommit(window);
    };
    slider.current = createRangeSlider(
      overviewEl,
      overviewOptions({ live: current, width, hooks: {} }),
      current().model.data,
      {
        get: () => windowRef.current,
        set: setWindow,
        bounds,
        onStart: () => {
          cancelEase.current();
          hideTip();
        },
        onEnd: commit,
      },
    );
    const detachGestures = attachGestures(u.over, {
      get: () => windowRef.current,
      set: setWindow,
      bounds,
      onStart: () => {
        cancelEase.current();
        hideTip();
      },
      onEnd: commit,
    });

    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        hideTip();
      }
    };
    const onPointerDown = (event: PointerEvent) => {
      if (!(event.target instanceof Node) || !host.contains(event.target)) {
        hideTip();
      }
    };
    document.addEventListener('keydown', onKeyDown);
    document.addEventListener('pointerdown', onPointerDown);

    let fontSize = hostFontSize(host);
    const observer = new ResizeObserver(() => {
      if (hostFontSize(host) !== fontSize) {
        fontSize = hostFontSize(host);
        setTheme(resolveChartTheme(host));
        return;
      }
      const next = Math.max(1, plotEl.clientWidth);
      u.setSize({ width: next, height: Math.max(1, plotEl.clientHeight) });
      slider.current?.setWidth(next);
    });
    observer.observe(plotEl);

    return () => {
      cancelEase.current();
      observer.disconnect();
      document.removeEventListener('keydown', onKeyDown);
      document.removeEventListener('pointerdown', onPointerDown);
      detachGestures();
      slider.current?.destroy();
      slider.current = null;
      u.destroy();
      plot.current = null;
      delete plotEl.dataset.testid;
      tooltip.hidden = true;
      hover.hidden = true;
      pulse.hidden = true;
    };
  }, [font, hasTreatments, surfaceTestId]);

  // New data, loaded range, thresholds, unit or locale: same instances, window kept.
  const builtModel = useRef<PlotModel | null>(null);
  useEffect(() => {
    const u = plot.current;
    if (!u) {
      return;
    }
    if (builtModel.current === null) {
      builtModel.current = model;
      return;
    }
    if (builtModel.current === model) {
      return;
    }
    builtModel.current = model;
    programmatic.current = true;
    u.batch(() => {
      u.setData(model.data, false);
      u.setScale('x', { min: windowRef.current.start, max: windowRef.current.end });
    });
    slider.current?.setData(model.data, model.loaded);
    programmatic.current = false;
  }, [model, font, hasTreatments]);

  // New colours: redraw with the same data (the line's gradient is rebuilt with the paths). Only once the plot
  // has drawn: before its first commit, `redraw(true)` would replace the initial window with an empty one.
  useEffect(() => {
    const u = plot.current;
    if (u?.status === 1) {
      u.redraw(true, false);
      slider.current?.redraw();
    }
  }, [theme]);

  // A window from the buttons or presets: ease to it.
  const appliedSeq = useRef(request.seq);
  useEffect(() => {
    if (appliedSeq.current === request.seq) {
      return;
    }
    appliedSeq.current = request.seq;
    cancelEase.current();
    const u = plot.current;
    if (!u) {
      windowRef.current = request.window;
      return;
    }
    if (sameWindow(windowOf(u), request.window)) {
      return;
    }
    // Through `plot`: a rebuild during the transition cancels it (cleanup above) and never draws on a
    // destroyed plot.
    const apply = (window: TimeWindow) => {
      if (plot.current) {
        programmatic.current = true;
        setWindowNow(plot.current, window);
        programmatic.current = false;
      }
    };
    cancelEase.current = animateWindow(windowOf(u), request.window, apply, {
      reducedMotion: !request.ease || (live.current?.theme.reducedMotion ?? true),
    });
  }, [request]);

  // The newest reading changed (a live update): pulse three times, unless stale or motion is reduced (the
  // class is motion-safe; the host is hidden under forced colours).
  const newestAt = model.points.at(-1)?.at;
  const seenNewest = useRef(newestAt);
  useEffect(() => {
    const ring = ringRef.current;
    if (!ring || seenNewest.current === newestAt) {
      return;
    }
    const first = seenNewest.current === undefined;
    seenNewest.current = newestAt;
    if (first || isStale || newestAt === undefined) {
      return;
    }
    const pulseClasses = pulseActiveClasses.split(' ');
    ring.classList.remove(...pulseClasses);
    // Restart the animation if one is still running.
    ring.getBoundingClientRect();
    ring.classList.add(...pulseClasses);
    const stop = () => {
      ring.classList.remove(...pulseClasses);
    };
    ring.addEventListener('animationend', stop, { once: true });
    return () => {
      ring.removeEventListener('animationend', stop);
    };
  }, [newestAt, isStale]);

  return (
    <div ref={hostRef} className={hostClasses}>
      <span className={unitClasses}>{model.text.unit}</span>
      <div ref={plotRef} className={plotClasses} />
      <div ref={overviewRef} data-testid="glucose-chart-slider" className={overviewClasses} />
      <span ref={hoverRef} hidden className={hoverRingClasses} />
      <div
        ref={pulseRef}
        hidden
        data-testid="glucose-chart-pulse-host"
        className={pulseHostClasses}
      >
        <span ref={ringRef} data-testid="glucose-chart-pulse" className={pulseRingClasses} />
      </div>
      <div ref={tooltipRef} hidden className={tooltipHostClasses} />
    </div>
  );
}
