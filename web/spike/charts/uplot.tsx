import 'uplot/dist/uPlot.min.css';

import { memo, useEffect, useLayoutEffect, useRef } from 'react';
import uPlot from 'uplot';

import {
  axisLabel,
  formatValue,
  lowerBound,
  MARKS_SPAN,
  shapeOf,
  timeTicks,
  tooltipTime,
  type TimeWindow,
} from '../data';
import { attachGestures } from '../gestures';
import { perFrame, type ChartProps } from './types';

const windowOf = (u: uPlot): TimeWindow => ({
  start: u.scales.x?.min ?? 0,
  end: u.scales.x?.max ?? 0,
});
const marksMode = (u: uPlot) => {
  const w = windowOf(u);
  return w.end - w.start <= MARKS_SPAN;
};

function ChartImpl({ series, resolved: c, request, onWindowChange, width, height }: ChartProps) {
  const ref = useRef<HTMLDivElement>(null);
  const tipRef = useRef<HTMLDivElement>(null);
  const plotRef = useRef<uPlot | null>(null);
  const windowRef = useRef<TimeWindow>(request);
  const size = useRef({ width, height });
  const report = useRef(onWindowChange);
  useLayoutEffect(() => {
    size.current = { width, height };
    report.current = onWindowChange;
  }, [width, height, onWindowChange]);

  useEffect(() => {
    const el = ref.current;
    const tip = tipRef.current;
    if (!el || !tip) return;
    const pts = series.points;
    const xs = pts.map((p) => p.t);
    const ys = pts.map((p) => p.v);
    const font = '12px Inter Variable, sans-serif';
    const dpr = devicePixelRatio;
    const reportFrame = perFrame((w: TimeWindow) => {
      report.current(w);
    });
    const hline = (u: uPlot, v: number, color: string) => {
      const ctx = u.ctx;
      const y = Math.round(u.valToPos(v, 'y', true));
      ctx.save();
      ctx.strokeStyle = color;
      ctx.lineWidth = 1.5 * dpr;
      ctx.setLineDash([6 * dpr, 4 * dpr]);
      ctx.beginPath();
      ctx.moveTo(u.bbox.left, y);
      ctx.lineTo(u.bbox.left + u.bbox.width, y);
      ctx.stroke();
      ctx.restore();
    };
    const opts: uPlot.Options = {
      width: size.current.width,
      height: size.current.height,
      ms: 1,
      legend: { show: false },
      // Built-in drag-to-zoom (select a range) is turned off: it conflicts with drag to pan.
      cursor: {
        drag: { x: false, y: false, setScale: false },
        points: { size: 8, fill: c.line, stroke: c.surface },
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
          grid: { show: false },
          ticks: { stroke: c.border },
          splits: (u) => timeTicks(windowOf(u), Math.max(3, Math.floor(u.bbox.width / dpr / 90))),
          values: (u, splits) => {
            const w = windowOf(u);
            return splits.map((s) => axisLabel(s, w.end - w.start));
          },
        },
        {
          stroke: c.muted,
          font,
          size: 48,
          grid: { show: false },
          ticks: { stroke: c.border },
          splits: () => [series.low, series.targetLow, series.targetHigh, series.high],
        },
      ],
      series: [
        {},
        {
          // Evaluated on every redraw: no line when shaped marks are shown (≤ 3 h).
          stroke: (u) => (marksMode(u) ? 'transparent' : c.line),
          width: 2,
          points: { show: false },
        },
      ],
      hooks: {
        drawClear: [
          (u) => {
            const ctx = u.ctx;
            const top = u.valToPos(series.targetHigh, 'y', true);
            const bottom = u.valToPos(series.targetLow, 'y', true);
            ctx.fillStyle = c.band;
            ctx.fillRect(u.bbox.left, top, u.bbox.width, bottom - top);
          },
        ],
        draw: [
          (u) => {
            hline(u, series.low, c.low);
            hline(u, series.high, c.high);
            if (!marksMode(u)) return;
            const w = windowOf(u);
            const ctx = u.ctx;
            const r = 5.5 * dpr;
            ctx.save();
            ctx.beginPath();
            ctx.rect(u.bbox.left, u.bbox.top, u.bbox.width, u.bbox.height);
            ctx.clip();
            const last = lowerBound(pts, w.end + 1);
            for (
              let i = Math.max(0, lowerBound(pts, w.start) - 1);
              i <= Math.min(pts.length - 1, last);
              i++
            ) {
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
            ctx.restore();
          },
        ],
        setScale: [
          (u, key) => {
            if (key !== 'x') return;
            windowRef.current = windowOf(u);
            reportFrame(windowRef.current);
          },
        ],
        // Tooltip: a plain div moved with CSSOM (CSP-safe), text via textContent.
        setCursor: [
          (u) => {
            const idx = u.cursor.idx;
            const p = idx == null ? undefined : pts[idx];
            if (!p || u.cursor.left == null || u.cursor.left < 0) {
              tip.hidden = true;
              return;
            }
            tip.hidden = false;
            tip.textContent = `${tooltipTime(p.t)}\n${formatValue(p.v, series.unit)}`;
            const x = u.valToPos(p.t, 'x') + u.over.offsetLeft;
            const y = u.valToPos(p.v, 'y') + u.over.offsetTop;
            const flip = x > u.over.offsetLeft + u.over.clientWidth / 2;
            tip.style.transform = `translate(${String(flip ? x - 12 : x + 12)}px, ${String(y)}px) translate(${flip ? '-100%' : '0'}, -50%)`;
          },
        ],
      },
    };
    const u = new uPlot(opts, [xs, ys], el);
    plotRef.current = u;
    const detach = attachGestures(u.over, {
      plot: () => ({ left: 0, width: u.over.clientWidth }),
      get: () => windowOf(u),
      set: (w) => {
        u.setScale('x', { min: w.start, max: w.end });
      },
    });
    return () => {
      detach();
      u.destroy();
      plotRef.current = null;
    };
  }, [series, c]);

  useEffect(() => {
    plotRef.current?.setSize({ width, height });
  }, [width, height]);

  useEffect(() => {
    windowRef.current = { start: request.start, end: request.end };
    plotRef.current?.setScale('x', { min: request.start, max: request.end });
  }, [request]);

  return (
    <div className="spike-plot relative" data-testid="plot">
      <div ref={ref} />
      <div
        ref={tipRef}
        hidden
        className="spike-tooltip pointer-events-none absolute top-0 left-0 z-10 rounded-md border border-border bg-surface-raised px-2 py-1 text-sm whitespace-pre text-on-surface shadow-md"
      />
    </div>
  );
}

export const Chart = memo(ChartImpl);
