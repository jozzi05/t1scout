import { LineChart, ScatterChart } from 'echarts/charts';
import {
  AriaComponent,
  DataZoomInsideComponent,
  DataZoomSliderComponent,
  GridComponent,
  MarkAreaComponent,
  MarkLineComponent,
  TooltipComponent,
} from 'echarts/components';
import * as echarts from 'echarts/core';
import { CanvasRenderer } from 'echarts/renderers';
import { memo, useEffect, useLayoutEffect, useRef } from 'react';

import {
  axisLabel,
  DATA_END,
  DATA_START,
  formatValue,
  MARKS_SPAN,
  MIN_SPAN,
  shapeOf,
  tooltipTime,
  type Point,
  type TimeWindow,
} from '../data';
import { perFrame, type ChartProps } from './types';

echarts.use([
  AriaComponent,
  LineChart,
  ScatterChart,
  GridComponent,
  MarkAreaComponent,
  MarkLineComponent,
  TooltipComponent,
  DataZoomInsideComponent,
  DataZoomSliderComponent,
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

/** The visible window from a `datazoom` event: percentages (inside/slider) or values (dispatchAction). */
function windowOf(p: ZoomPayload, prev: TimeWindow): TimeWindow {
  const z = p.batch?.[0] ?? p;
  if (z.startValue !== undefined && z.endValue !== undefined)
    return { start: z.startValue, end: z.endValue };
  if (z.start !== undefined && z.end !== undefined)
    return { start: DATA_START + (z.start / 100) * FULL, end: DATA_START + (z.end / 100) * FULL };
  return prev;
}

function ChartImpl({ series, resolved: c, request, onWindowChange, width, height }: ChartProps) {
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
    const chart = echarts.init(el, null, {
      width: size.current.width,
      height: size.current.height,
    });
    chartRef.current = chart;
    const data: Datum[] = series.points.map((p) => [p.t, p.v, p.range]);
    const label = { color: c.muted, fontSize: 12, fontFamily: 'Inter Variable, sans-serif' };
    let marks = false;
    const applyMarks = (w: TimeWindow) => {
      const want = w.end - w.start <= MARKS_SPAN;
      if (want === marks) return;
      marks = want;
      chart.setOption({
        series: [
          { id: 'line', lineStyle: { opacity: want ? 0 : 1 } },
          { id: 'marks', data: want ? data : [] },
        ],
      });
    };
    chart.setOption({
      animation: false,
      useUTC: true,
      // Generated description (aria-label on the container) for screen readers.
      aria: { enabled: true },
      grid: { left: 48, right: 16, top: 8, bottom: 72 },
      tooltip: {
        trigger: 'axis',
        triggerOn: 'mousemove|click',
        className: 'spike-tooltip',
        transitionDuration: 0,
        confine: true,
        backgroundColor: c.surface,
        borderColor: c.border,
        textStyle: { color: c.text, fontSize: 13, fontFamily: 'Inter Variable, sans-serif' },
        axisPointer: { type: 'line', lineStyle: { color: c.muted } },
        // Plain text + <br> only: markers with inline style="" would be set via innerHTML and break style-src.
        formatter: (params: unknown) => {
          const list = params as { seriesId?: string; value: Datum }[];
          const d = list.find((x) => x.seriesId === 'line')?.value;
          return d ? `${tooltipTime(d[0])}<br>${formatValue(d[1], series.unit)}` : '';
        },
      },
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
        axisTick: { customValues: [series.low, series.targetLow, series.targetHigh, series.high] },
        axisLine: { show: true, lineStyle: { color: c.border } },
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
          height: 28,
          bottom: 8,
          minValueSpan: MIN_SPAN,
          showDetail: false,
          throttle: 0,
          borderColor: c.border,
          textStyle: label,
          dataBackground: { lineStyle: { color: c.muted }, areaStyle: { color: c.band } },
        },
      ],
      series: [
        {
          id: 'line',
          type: 'line',
          data,
          showSymbol: false,
          lineStyle: { color: c.line, width: 2 },
          itemStyle: { color: c.line },
          sampling: 'lttb',
          markArea: {
            silent: true,
            itemStyle: { color: c.band },
            data: [[{ yAxis: series.targetLow }, { yAxis: series.targetHigh }]],
          },
          markLine: {
            silent: true,
            symbol: 'none',
            label: { show: false },
            data: [
              { yAxis: series.low, lineStyle: { color: c.low, type: [6, 4], width: 1.5 } },
              { yAxis: series.high, lineStyle: { color: c.high, type: [6, 4], width: 1.5 } },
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
  }, [series, c]);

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
