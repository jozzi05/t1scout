// The only module that imports ECharts at runtime. Loaded lazily through LazyEChart.tsx, so ECharts stays out of
// the initial bundle. Registers only the chart types and components our charts use (tree-shaken `echarts/core`).
import { LineChart, ScatterChart } from 'echarts/charts';
import {
  DataZoomInsideComponent,
  DataZoomSliderComponent,
  GridComponent,
  MarkAreaComponent,
  MarkLineComponent,
  TooltipComponent,
  VisualMapPiecewiseComponent,
} from 'echarts/components';
import { init, use as registerModules } from 'echarts/core';
import { CanvasRenderer } from 'echarts/renderers';
import { useEffect, useLayoutEffect, useRef } from 'react';

import { hostFontSize, resolveChartTheme, subscribeThemeChanges, type ChartTheme } from './theme';
import type { ChartAction, ChartApi, ChartOption } from './types';

registerModules([
  LineChart,
  ScatterChart,
  GridComponent,
  MarkAreaComponent,
  MarkLineComponent,
  TooltipComponent,
  DataZoomInsideComponent,
  DataZoomSliderComponent,
  VisualMapPiecewiseComponent,
  CanvasRenderer,
]);

export interface EChartProps {
  /** The full option for a theme. Memoise it: a new function rebuilds the chart (series replaced by `id`). */
  build: (theme: ChartTheme) => ChartOption;
  /** A small option merged after `build`, for changes during interaction (memoise it as well). */
  update?: (theme: ChartTheme) => ChartOption;
  /** ECharts `datazoom` events: gestures, slider drags and dispatched zoom actions. */
  onDataZoom?: (payload: unknown) => void;
  /** Host width in CSS px, after each resize. */
  onResize?: (width: number) => void;
  /** Receives the actions callers may dispatch (zoom); `null` after unmount. */
  apiRef?: { current: ChartApi | null };
}

const hostClasses = 'size-full font-body text-sm';

/**
 * A canvas ECharts instance in a host `div` sized by its parent: `init`, `setOption`, `resize` on
 * `ResizeObserver`, `dispose` on unmount. Theme tokens are resolved on mount and again when the colour
 * scheme, contrast, forced colours, motion preference or font size change, and the option is rebuilt.
 * Escape, or a pointer press outside the chart, hides the tooltip (WCAG 1.4.13).
 */
export default function EChart({
  build,
  update,
  onDataZoom,
  onResize,
  apiRef,
  surfaceTestId,
}: EChartProps & { surfaceTestId: string }) {
  const hostRef = useRef<HTMLDivElement>(null);
  const redrawRef = useRef<(() => void) | null>(null);
  const reupdateRef = useRef<(() => void) | null>(null);
  const latest = useRef({ build, update, onDataZoom, onResize });

  useLayoutEffect(() => {
    latest.current = { build, update, onDataZoom, onResize };
  });

  useEffect(() => {
    const host = hostRef.current;
    if (!host) {
      return;
    }
    const chart = init(host, null, { renderer: 'canvas' });
    let theme = resolveChartTheme(host);
    let first = true;
    const draw = () => {
      const { build: buildNow, update: updateNow } = latest.current;
      chart.setOption(buildNow(theme), first ? {} : { replaceMerge: ['series'] });
      first = false;
      if (updateNow) {
        chart.setOption(updateNow(theme));
      }
    };
    const retheme = () => {
      theme = resolveChartTheme(host);
      draw();
    };
    redrawRef.current = draw;
    reupdateRef.current = () => {
      const updateNow = latest.current.update;
      if (updateNow) {
        chart.setOption(updateNow(theme));
      }
    };
    draw();

    const hideTip = () => {
      chart.dispatchAction({ type: 'hideTip' });
    };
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

    chart.on('datazoom', (payload) => {
      latest.current.onDataZoom?.(payload);
    });

    const observer = new ResizeObserver(() => {
      chart.resize();
      if (hostFontSize(host) !== theme.fontSize) {
        retheme();
      }
      latest.current.onResize?.(host.clientWidth);
    });
    observer.observe(host);
    const unsubscribe = subscribeThemeChanges(retheme);

    if (apiRef) {
      apiRef.current = {
        dispatchAction: (action: ChartAction) => {
          chart.dispatchAction(action);
        },
      };
    }

    return () => {
      if (apiRef) {
        apiRef.current = null;
      }
      redrawRef.current = null;
      reupdateRef.current = null;
      unsubscribe();
      observer.disconnect();
      document.removeEventListener('keydown', onKeyDown);
      document.removeEventListener('pointerdown', onPointerDown);
      chart.dispose();
    };
  }, [apiRef]);

  // A new `build` (data, unit, locale…) rebuilds the option; the mount effect has drawn the first one.
  const builtWith = useRef(build);
  useEffect(() => {
    if (builtWith.current === build) {
      return;
    }
    builtWith.current = build;
    redrawRef.current?.();
  }, [build]);

  const updatedWith = useRef(update);
  useEffect(() => {
    if (updatedWith.current === update) {
      return;
    }
    updatedWith.current = update;
    reupdateRef.current?.();
  }, [update]);

  return <div ref={hostRef} data-testid={surfaceTestId} className={hostClasses} />;
}
