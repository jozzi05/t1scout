import 'uplot/dist/uPlot.min.css';

import { memo, useEffect, useLayoutEffect, useRef } from 'react';
import uPlot from 'uplot';

import { axisLabel, lowerBound, MARKS_SPAN, shapeOf, timeTicks, type TimeWindow } from '../data';
import { attachGestures } from '../gestures';
import { animateWindow, nightBands, NOW, RANGE_DOT_CLASSES, tipHtml, tipModel } from '../style';
import { withAlpha } from '../theme';
import { perFrame, type ChartProps } from './types';
import { rangeFill, rangeStroke, softFill } from './uplot-paint';
import { createRanger, PLOT_LEFT, PLOT_RIGHT, RANGER_HEIGHT, type Ranger } from './uplot-ranger';

/** Space between the chart and the slider (CSS px, mt-2). */
const GAP = 8;
const windowOf = (u: uPlot): TimeWindow => ({
  start: u.scales.x?.min ?? 0,
  end: u.scales.x?.max ?? 0,
});
const marksMode = (u: uPlot) => {
  const w = windowOf(u);
  return w.end - w.start <= MARKS_SPAN;
};

function ChartImpl({
  series,
  resolved: c,
  request,
  onWindowChange,
  width,
  height,
  style,
}: ChartProps) {
  const wrapRef = useRef<HTMLDivElement>(null);
  const ref = useRef<HTMLDivElement>(null);
  const rangerRef = useRef<HTMLDivElement>(null);
  const tipRef = useRef<HTMLDivElement>(null);
  const pulseRef = useRef<HTMLDivElement>(null);
  const plotRef = useRef<uPlot | null>(null);
  const rangerApi = useRef<Ranger | null>(null);
  const windowRef = useRef<TimeWindow>(request);
  const size = useRef({ width, height });
  const report = useRef(onWindowChange);
  const styleRef = useRef(style);
  const cancelAnim = useRef<() => void>(() => undefined);
  useLayoutEffect(() => {
    size.current = { width, height };
    report.current = onWindowChange;
    styleRef.current = style;
  }, [width, height, onWindowChange, style]);

  useEffect(() => {
    const wrap = wrapRef.current;
    const el = ref.current;
    const tip = tipRef.current;
    const pulse = pulseRef.current;
    const rangerEl = rangerRef.current;
    if (!wrap || !el || !tip || !pulse || !rangerEl) return;
    const fancy = style === 'fancy';
    const pts = series.points;
    const xs = pts.map((p) => p.t);
    const ys = pts.map((p) => p.v);
    const last = pts[pts.length - 1];
    const font = '12px Inter Variable, system-ui, sans-serif';
    const dpr = devicePixelRatio;
    const nights = fancy ? nightBands() : [];
    let tipIdx: number | null | undefined = -1;
    let tipSize = { w: 0, h: 0 };
    const stroke = rangeStroke(series, c);
    const spline = uPlot.paths.spline?.();
    const area = fancy ? rangeFill(series, c, 0.3) : softFill(c);
    const reportFrame = perFrame((w: TimeWindow) => {
      report.current(w);
    });
    const clip = (u: uPlot) => {
      u.ctx.beginPath();
      u.ctx.rect(u.bbox.left, u.bbox.top, u.bbox.width, u.bbox.height);
      u.ctx.clip();
    };
    const hline = (u: uPlot, v: number, color: string) => {
      const ctx = u.ctx;
      const y = Math.round(u.valToPos(v, 'y', true));
      ctx.strokeStyle = withAlpha(color, 0.85);
      ctx.lineWidth = 1.5 * dpr;
      ctx.setLineDash([4 * dpr, 4 * dpr]);
      ctx.beginPath();
      ctx.moveTo(u.bbox.left, y);
      ctx.lineTo(u.bbox.left + u.bbox.width, y);
      ctx.stroke();
      ctx.setLineDash([]);
    };
    const drawMarks = (u: uPlot) => {
      const ctx = u.ctx;
      const w = windowOf(u);
      const r = 5.5 * dpr;
      const end = Math.min(pts.length - 1, lowerBound(pts, w.end + 1));
      for (let i = Math.max(0, lowerBound(pts, w.start) - 1); i <= end; i++) {
        const p = pts[i];
        if (!p) continue;
        const x = u.valToPos(p.t, 'x', true);
        const y = u.valToPos(p.v, 'y', true);
        ctx.fillStyle = c.range[p.range];
        ctx.beginPath();
        const s = shapeOf(p.range);
        if (s === 'circle') ctx.arc(x, y, r * 0.9, 0, 2 * Math.PI);
        else {
          const k = s === 'up' ? 1 : -1;
          ctx.moveTo(x, y - k * r);
          ctx.lineTo(x + r, y + k * r * 0.85);
          ctx.lineTo(x - r, y + k * r * 0.85);
          ctx.closePath();
        }
        ctx.fill();
      }
    };
    const opts: uPlot.Options = {
      width: size.current.width,
      height: size.current.height - RANGER_HEIGHT - GAP,
      ms: 1,
      legend: { show: false },
      // Same left/right plot edges as the slider below.
      padding: [8, PLOT_RIGHT, 0, 0],
      // Built-in drag-to-zoom (select a range) is turned off: it conflicts with drag to pan.
      cursor: {
        drag: { x: false, y: false, setScale: false },
        // Highlighted point on hover (crosshair styled in spike.css); range-coloured in the fancy style.
        points: {
          size: 10,
          width: 2,
          stroke: () => c.surface,
          fill: (u) => {
            const p = pts[u.cursor.idx ?? -1];
            return fancy && p ? c.range[p.range] : c.accent;
          },
        },
        y: false,
      },
      scales: {
        x: { time: true, min: windowRef.current.start, max: windowRef.current.end },
        y: { range: [series.yMin, series.yMax] },
      },
      axes: [
        {
          stroke: c.muted,
          font,
          size: 30,
          grid: { show: false },
          ticks: { show: false },
          splits: (u) => timeTicks(windowOf(u), Math.max(3, Math.floor(u.bbox.width / dpr / 90))),
          values: (u, splits) => {
            const w = windowOf(u);
            return splits.map((s) => axisLabel(s, w.end - w.start));
          },
        },
        {
          stroke: c.muted,
          font,
          size: PLOT_LEFT,
          gap: 6,
          grid: { stroke: c.grid, width: 1 },
          ticks: { show: false },
          splits: () => [series.low, series.targetLow, series.targetHigh, series.high],
        },
      ],
      series: [
        {},
        {
          // Evaluated on every redraw: no line or area when shaped marks are shown (≤ 3 h).
          stroke: (u) => (marksMode(u) ? 'transparent' : fancy ? stroke(u) : c.accent),
          fill: (u) => (marksMode(u) ? 'transparent' : area(u)),
          width: 2,
          ...(fancy && spline ? { paths: spline } : {}),
          points: { show: false },
        },
      ],
      hooks: {
        drawClear: [
          (u) => {
            const ctx = u.ctx;
            ctx.save();
            clip(u);
            ctx.fillStyle = c.night;
            for (const n of nights) {
              const x0 = u.valToPos(n.start, 'x', true);
              ctx.fillRect(x0, u.bbox.top, u.valToPos(n.end, 'x', true) - x0, u.bbox.height);
            }
            const top = u.valToPos(series.targetHigh, 'y', true);
            const bottom = u.valToPos(series.targetLow, 'y', true);
            ctx.fillStyle = c.band;
            ctx.fillRect(u.bbox.left, top, u.bbox.width, bottom - top);
            ctx.restore();
          },
        ],
        draw: [
          (u) => {
            const ctx = u.ctx;
            const marks = marksMode(u);
            ctx.save();
            clip(u);
            hline(u, series.low, c.low);
            hline(u, series.high, c.high);
            if (fancy) {
              // "Now" marker at the latest reading.
              const x = Math.round(u.valToPos(NOW, 'x', true));
              ctx.strokeStyle = c.muted;
              ctx.lineWidth = 1.5 * dpr;
              ctx.setLineDash([2 * dpr, 3 * dpr]);
              ctx.beginPath();
              ctx.moveTo(x, u.bbox.top);
              ctx.lineTo(x, u.bbox.top + u.bbox.height);
              ctx.stroke();
              ctx.setLineDash([]);
              // Glow: stroke the line's cached path once more with a canvas shadow (uPlot has no option for it).
              const path = (u.series[1] as { _paths?: { stroke?: Path2D } | null })._paths?.stroke;
              if (path && !marks) {
                ctx.shadowColor = withAlpha(c.accent, 0.6);
                ctx.shadowBlur = 8 * dpr;
                ctx.lineWidth = 2 * dpr;
                ctx.strokeStyle = stroke(u);
                ctx.stroke(path);
                ctx.shadowBlur = 0;
              }
            }
            if (marks) drawMarks(u);
            ctx.restore();
            // Pulsing latest-reading dot: a DOM element with a CSS animation, moved with CSSOM.
            if (fancy && last) {
              const x = u.valToPos(last.t, 'x');
              const inside = x >= -0.5 && x <= u.over.clientWidth + 0.5;
              pulse.hidden = !inside;
              if (inside)
                pulse.style.transform = `translate(${String(x + u.over.offsetLeft)}px, ${String(u.valToPos(last.v, 'y') + u.over.offsetTop)}px)`;
            }
          },
        ],
        setScale: [
          (u, key) => {
            if (key !== 'x') return;
            windowRef.current = windowOf(u);
            // Synchronously, so the slider never lags a frame behind the chart.
            rangerApi.current?.sync(windowRef.current);
            reportFrame(windowRef.current);
          },
        ],
        // Tooltip: a card in a plain div, moved with CSSOM (CSP-safe) and kept inside the chart.
        setCursor: [
          (u) => {
            const idx = u.cursor.idx;
            const p = idx == null ? undefined : pts[idx];
            const m =
              idx == null || u.cursor.left == null || u.cursor.left < 0
                ? null
                : tipModel(pts, idx, series.unit);
            if (!m || !p) {
              tip.hidden = true;
              tipIdx = -1;
              return;
            }
            tip.hidden = false;
            // New content (and one layout read for its size) only when the hovered point changes.
            if (idx !== tipIdx) {
              tipIdx = idx;
              tip.innerHTML = tipHtml(m, style);
              tipSize = { w: tip.offsetWidth, h: tip.offsetHeight };
            }
            const x = u.valToPos(p.t, 'x') + u.over.offsetLeft;
            const y = u.valToPos(p.v, 'y') + u.over.offsetTop;
            const { w, h } = tipSize;
            const left = x + 14 + w > wrap.clientWidth ? x - 14 - w : x + 14;
            const top = Math.min(
              Math.max(0, y - h / 2),
              u.over.offsetTop + u.over.clientHeight - h,
            );
            tip.style.transform = `translate(${String(Math.min(Math.max(0, left), wrap.clientWidth - w))}px, ${String(Math.max(0, top))}px)`;
          },
        ],
      },
    };
    const u = new uPlot(opts, [xs, ys], el);
    plotRef.current = u;
    // User input (gestures, slider) stops a running preset transition.
    const setWindow = (w: TimeWindow) => {
      cancelAnim.current();
      u.setScale('x', { min: w.start, max: w.end });
    };
    rangerApi.current = createRanger(rangerEl, {
      xs,
      ys,
      series,
      colors: c,
      style,
      width: size.current.width,
      get: () => windowRef.current,
      set: setWindow,
    });
    const detach = attachGestures(u.over, {
      plot: () => ({ left: 0, width: u.over.clientWidth }),
      get: () => windowOf(u),
      set: setWindow,
    });
    return () => {
      cancelAnim.current();
      detach();
      // The same DOM nodes are reused by the next build (e.g. fancy → clean): hide what this one showed.
      pulse.hidden = true;
      tip.hidden = true;
      rangerApi.current?.destroy();
      rangerApi.current = null;
      u.destroy();
      plotRef.current = null;
    };
  }, [series, c, style]);

  useEffect(() => {
    plotRef.current?.setSize({ width, height: height - RANGER_HEIGHT - GAP });
    rangerApi.current?.setSize(width);
  }, [width, height]);

  useEffect(() => {
    const u = plotRef.current;
    const to = { start: request.start, end: request.end };
    cancelAnim.current();
    if (!u) {
      windowRef.current = to;
      return;
    }
    // Through plotRef: a rebuild during the transition cancels it (cleanup above) and never draws on a
    // destroyed plot.
    const apply = (w: TimeWindow) => {
      plotRef.current?.setScale('x', { min: w.start, max: w.end });
    };
    // Fancy: ease to the preset (our own rAF easing: uPlot has no animation). Off under reduced motion.
    if (styleRef.current === 'fancy') cancelAnim.current = animateWindow(windowOf(u), to, apply);
    else apply(to);
  }, [request]);

  const lastRange = series.points[series.points.length - 1]?.range ?? 'in-range';
  return (
    <div>
      <div ref={wrapRef} className="spike-plot relative" data-testid="plot">
        <div ref={ref} />
        <div
          ref={tipRef}
          hidden
          className="spike-tooltip pointer-events-none absolute top-0 left-0 z-10 whitespace-nowrap"
        />
        <div
          ref={pulseRef}
          hidden
          aria-hidden="true"
          className={`spike-pulse ${RANGE_DOT_CLASSES[lastRange]}`}
        />
      </div>
      <div
        ref={rangerRef}
        className={`spike-ranger mt-2${style === 'fancy' ? ' spike-ranger-fancy' : ''}`}
        data-testid="slider"
      />
    </div>
  );
}

export const Chart = memo(ChartImpl);
