import { EffectScatterChart, LineChart, ScatterChart } from 'echarts/charts';
import {
  AriaComponent,
  DataZoomInsideComponent,
  DataZoomSliderComponent,
  GridComponent,
  MarkAreaComponent,
  MarkLineComponent,
  TooltipComponent,
  VisualMapPiecewiseComponent,
} from 'echarts/components';
import * as echarts from 'echarts/core';
import { CanvasRenderer } from 'echarts/renderers';
import { memo, useEffect, useLayoutEffect, useRef } from 'react';

import {
  axisLabel,
  DATA_END,
  DATA_START,
  MARKS_SPAN,
  MIN_SPAN,
  shapeOf,
  type Point,
  type TimeWindow,
} from '../data';
import {
  areaAlpha,
  nightBands,
  NOW,
  prefersReducedMotion,
  rangeStops,
  tipHtml,
  tipModel,
} from '../style';
import { withAlpha } from '../theme';
import { perFrame, type ChartProps } from './types';

echarts.use([
  AriaComponent,
  LineChart,
  ScatterChart,
  EffectScatterChart,
  GridComponent,
  MarkAreaComponent,
  MarkLineComponent,
  TooltipComponent,
  DataZoomInsideComponent,
  DataZoomSliderComponent,
  VisualMapPiecewiseComponent,
  CanvasRenderer,
]);

type Datum = [number, number, Point['range']];
interface ZoomPayload {
  start?: number;
  end?: number;
  startValue?: number;
  endValue?: number;
  batch?: ZoomPayload[];
}

const FULL = DATA_END - DATA_START;
const FONT = 'Inter Variable, system-ui, sans-serif';

/** The visible window from a `datazoom` event: percentages (inside/slider) or values (dispatchAction). */
function windowOf(p: ZoomPayload, prev: TimeWindow): TimeWindow {
  const z = p.batch?.[0] ?? p;
  if (z.startValue !== undefined && z.endValue !== undefined)
    return { start: z.startValue, end: z.endValue };
  if (z.start !== undefined && z.end !== undefined)
    return { start: DATA_START + (z.start / 100) * FULL, end: DATA_START + (z.end / 100) * FULL };
  return prev;
}

function ChartImpl({
  series,
  resolved: c,
  request,
  onWindowChange,
  width,
  height,
  style,
}: ChartProps) {
  const ref = useRef<HTMLDivElement>(null);
  const chartRef = useRef<echarts.ECharts | null>(null);
  const windowRef = useRef<TimeWindow>(request);
  const reportRef = useRef(perFrame(onWindowChange));
  const size = useRef({ width, height });
  useLayoutEffect(() => {
    size.current = { width, height };
  }, [width, height]);

  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const fancy = style === 'fancy';
    // Fancy uses ECharts' own animations (initial draw, updates, dataZoom/preset changes, tooltip and axis
    // pointer moves); off under prefers-reduced-motion. Clean keeps animation off, as measured first.
    const motion = fancy && !prefersReducedMotion();
    const chart = echarts.init(el, null, {
      width: size.current.width,
      height: size.current.height,
    });
    chartRef.current = chart;
    const pts = series.points;
    const data: Datum[] = pts.map((p) => [p.t, p.v, p.range]);
    const last = pts[pts.length - 1];
    const label = { color: c.muted, fontSize: 12, fontFamily: FONT };
    // Range colours as a vertical gradient. The slider overview line: relative to the line's bounding box, so the
    // stops only approximate the thresholds there.
    const rangeLine = new echarts.graphic.LinearGradient(
      0,
      0,
      0,
      1,
      rangeStops(series).map(({ offset, range }) => ({ offset, color: c.range[range] })),
    );
    // The main area: in pixels over the grid (global), fading, transparent below the target range. An explicit
    // colour replaces the visualMap colour for the area, which would paint the low colours under every reading.
    const top = 8;
    const bottom = size.current.height - 72;
    const areaGradient = new echarts.graphic.LinearGradient(
      0,
      top,
      0,
      bottom,
      rangeStops(series).map(({ offset, range }) => ({
        offset,
        color: withAlpha(c.range[range], areaAlpha(offset, range, 0.3)),
      })),
      true,
    );
    let marks = false;
    const applyMarks = (w: TimeWindow) => {
      const want = w.end - w.start <= MARKS_SPAN;
      if (want === marks) return;
      marks = want;
      chart.setOption({
        series: [
          {
            id: 'line',
            lineStyle: { opacity: want ? 0 : 1 },
            ...(fancy ? { areaStyle: { opacity: want ? 0 : 1 } } : {}),
          },
          { id: 'marks', data: want ? data : [] },
        ],
      });
    };
    chart.setOption({
      animation: motion,
      animationDuration: 700,
      animationDurationUpdate: 300,
      animationEasingUpdate: 'cubicOut',
      // The default (2000) turns animation off for series with more elements: the line has 4032 points.
      animationThreshold: 10_000,
      useUTC: true,
      // Generated description (aria-label on the container) for screen readers.
      aria: { enabled: true },
      grid: { left: 48, right: 16, top: 8, bottom: 72 },
      tooltip: {
        trigger: 'axis',
        triggerOn: 'mousemove|click',
        className: 'spike-tooltip',
        transitionDuration: motion ? 0.25 : 0,
        confine: true,
        // The card itself is our HTML (classes only: inline style="" would break style-src).
        padding: 0,
        borderWidth: 0,
        backgroundColor: 'transparent',
        shadowBlur: 0,
        shadowColor: 'transparent',
        extraCssText: 'box-shadow: none;',
        axisPointer: {
          type: 'line',
          animation: motion,
          lineStyle: { color: c.muted, type: [4, 4] },
        },
        formatter: (params: unknown) => {
          const list = params as { seriesId?: string; dataIndex: number }[];
          const hit = list.find((x) => x.seriesId === 'line');
          const m = hit ? tipModel(pts, hit.dataIndex, series.unit) : null;
          return m ? tipHtml(m, style) : '';
        },
      },
      ...(fancy
        ? {
            // Built in: line and area coloured by range, hard stops at the thresholds.
            visualMap: {
              type: 'piecewise',
              show: false,
              seriesIndex: 0,
              dimension: 1,
              pieces: [
                { lt: series.low, color: c.range['urgent-low'] },
                { gte: series.low, lt: series.targetLow, color: c.range.low },
                { gte: series.targetLow, lte: series.targetHigh, color: c.range['in-range'] },
                { gt: series.targetHigh, lte: series.high, color: c.range.high },
                { gt: series.high, color: c.range['urgent-high'] },
              ],
            },
          }
        : {}),
      xAxis: {
        type: 'time',
        min: DATA_START,
        max: DATA_END,
        axisLabel: {
          ...label,
          hideOverlap: true,
          formatter: (t: number) => axisLabel(t, windowRef.current.end - windowRef.current.start),
        },
        axisLine: { lineStyle: { color: c.border } },
        axisTick: { show: false },
        splitLine: { show: false },
      },
      yAxis: {
        type: 'value',
        min: series.yMin,
        max: series.yMax,
        axisLabel: {
          ...label,
          customValues: [series.low, series.targetLow, series.targetHigh, series.high],
        },
        axisTick: { show: false },
        axisLine: { show: false },
        splitLine: { show: false },
      },
      dataZoom: [
        {
          type: 'inside',
          xAxisIndex: 0,
          filterMode: 'weakFilter',
          startValue: windowRef.current.start,
          endValue: windowRef.current.end,
          minValueSpan: MIN_SPAN,
          // The default (100 ms) redraws pan/zoom at ~10 fps while frame times still look smooth.
          throttle: 0,
        },
        {
          type: 'slider',
          xAxisIndex: 0,
          filterMode: 'weakFilter',
          // Same plot edges as the grid (and as the uPlot slider).
          left: 48,
          right: 16,
          height: 28,
          bottom: 8,
          minValueSpan: MIN_SPAN,
          showDetail: false,
          throttle: 0,
          // Off: with it on (the default) a drag on the window body may start a new brushed range instead of
          // moving the window, unlike the uPlot slider. Dragging the window, the handles and the move bar stays.
          brushSelect: false,
          borderColor: c.border,
          textStyle: label,
          ...(fancy
            ? {
                borderRadius: 8,
                fillerColor: withAlpha(c.surface, 0.25),
                handleIcon: 'roundRect',
                handleSize: '70%',
                handleStyle: { color: c.accent, borderColor: c.surface, borderWidth: 1 },
                moveHandleStyle: { color: withAlpha(c.accent, 0.5) },
                dataBackground: {
                  lineStyle: { color: rangeLine, width: 1, opacity: 0.6 },
                  areaStyle: { color: withAlpha(c.muted, 0.1), opacity: 1 },
                },
                selectedDataBackground: {
                  lineStyle: { color: rangeLine, width: 1 },
                  areaStyle: { color: withAlpha(c.accent, 0.12), opacity: 1 },
                },
              }
            : {
                dataBackground: { lineStyle: { color: c.muted }, areaStyle: { color: c.band } },
              }),
        },
      ],
      series: [
        {
          id: 'line',
          type: 'line',
          data,
          showSymbol: false,
          smooth: fancy,
          lineStyle: fancy
            ? { width: 2, shadowBlur: 8, shadowColor: withAlpha(c.accent, 0.6) }
            : { color: c.accent, width: 2 },
          itemStyle: { color: c.accent },
          ...(fancy ? { areaStyle: { color: areaGradient, opacity: 1 } } : {}),
          sampling: 'lttb',
          markArea: {
            silent: true,
            data: [
              [
                { yAxis: series.targetLow, itemStyle: { color: c.band } },
                { yAxis: series.targetHigh },
              ],
              // Fancy: night hours (22:00–06:00) shaded.
              ...(fancy
                ? nightBands().map((n) => [
                    { xAxis: n.start, itemStyle: { color: c.night } },
                    { xAxis: n.end },
                  ])
                : []),
            ],
          },
          markLine: {
            silent: true,
            symbol: 'none',
            label: { show: false },
            animation: false,
            data: [
              { yAxis: series.low, lineStyle: { color: c.low, type: [4, 4], width: 1.5 } },
              { yAxis: series.high, lineStyle: { color: c.high, type: [4, 4], width: 1.5 } },
              ...(fancy
                ? [{ xAxis: NOW, lineStyle: { color: c.muted, type: [2, 3], width: 1.5 } }]
                : []),
            ],
          },
        },
        {
          id: 'marks',
          type: 'scatter',
          data: [],
          symbolSize: 11,
          silent: true,
          symbol: (v: Datum) => (shapeOf(v[2]) === 'circle' ? 'circle' : 'triangle'),
          symbolRotate: (v: Datum) => (shapeOf(v[2]) === 'down' ? 180 : 0),
          itemStyle: { color: (p: { data: Datum }) => c.range[p.data[2]] },
        },
        // Fancy: pulsing latest reading (built-in effectScatter ripple) on its own canvas layer (zlevel), so the
        // ripple doesn't repaint the line every frame. A still dot under reduced motion.
        ...(fancy && last
          ? [
              {
                id: 'latest',
                type: motion ? 'effectScatter' : 'scatter',
                zlevel: 1,
                silent: true,
                data: [[last.t, last.v]],
                symbolSize: 12,
                rippleEffect: { brushType: 'fill', scale: 3.2, period: 1.8 },
                itemStyle: { color: c.range[last.range], borderColor: c.surface, borderWidth: 2 },
              },
            ]
          : []),
      ],
    });
    applyMarks(windowRef.current);
    chart.on('datazoom', (e) => {
      const w = windowOf(e as ZoomPayload, windowRef.current);
      windowRef.current = w;
      applyMarks(w);
      reportRef.current(w);
    });
    return () => {
      chart.dispose();
      chartRef.current = null;
    };
  }, [series, c, style]);

  useEffect(() => {
    chartRef.current?.resize({ width, height });
  }, [width, height]);

  useEffect(() => {
    windowRef.current = { start: request.start, end: request.end };
    chartRef.current?.dispatchAction({
      type: 'dataZoom',
      dataZoomIndex: 0,
      startValue: request.start,
      endValue: request.end,
    });
  }, [request]);

  return <div ref={ref} className="spike-plot" data-testid="plot" />;
}

export const Chart = memo(ChartImpl);
