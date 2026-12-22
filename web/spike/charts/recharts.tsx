import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import {
  Brush,
  ComposedChart,
  Line,
  ReferenceArea,
  ReferenceLine,
  Scatter,
  Tooltip,
  XAxis,
  YAxis,
  type TooltipContentProps,
} from 'recharts';

import {
  axisLabel,
  formatValue,
  lowerBound,
  MARKS_SPAN,
  shapeOf,
  timeTicks,
  tooltipTime,
  type Point,
  type Series,
  type TimeWindow,
} from '../data';
import { attachGestures } from '../gestures';
import type { Colors } from '../theme';
import type { ChartProps } from './types';

const MARGIN = { top: 8, right: 16, bottom: 4, left: 0 };
const Y_WIDTH = 48;
const BRUSH_HEIGHT = 32;

function Mark({
  cx,
  cy,
  payload,
  colors,
}: {
  cx?: number;
  cy?: number;
  payload?: Point;
  colors: Colors;
}) {
  if (cx === undefined || cy === undefined || !payload) return null;
  const fill = colors.range[payload.range];
  const s = shapeOf(payload.range);
  if (s === 'circle') return <circle cx={cx} cy={cy} r={5} fill={fill} />;
  const d =
    s === 'up'
      ? `M${String(cx)},${String(cy - 6)}L${String(cx + 6)},${String(cy + 5)}L${String(cx - 6)},${String(cy + 5)}Z`
      : `M${String(cx)},${String(cy + 6)}L${String(cx + 6)},${String(cy - 5)}L${String(cx - 6)},${String(cy - 5)}Z`;
  return <path d={d} fill={fill} />;
}

function TooltipBody({
  active,
  payload,
  unit,
}: Partial<TooltipContentProps> & { unit: Series['unit'] }) {
  const p = (payload?.[0]?.payload as Point | undefined) ?? undefined;
  if (!active || !p) return null;
  return (
    <div className="spike-tooltip rounded-md border border-border bg-surface-raised px-2 py-1 text-sm whitespace-pre text-on-surface shadow-md">
      {`${tooltipTime(p.t)}\n${formatValue(p.v, unit)}`}
    </div>
  );
}

function ChartImpl({ series, colors, request, onWindowChange, width, height }: ChartProps) {
  const ref = useRef<HTMLDivElement>(null);
  const [win, setWin] = useState<TimeWindow>(request);
  const winRef = useRef(win);
  const pts = series.points;

  // The window is read by the gesture handler between renders, so the ref is written only where a window comes
  // from (gesture, Brush, preset request), never from a render or a passive effect that could lag behind.
  useEffect(() => {
    onWindowChange(win);
  }, [win, onWindowChange]);

  // Preset / reset from the page. The page only makes a new request object on a click.
  const [seenRequest, setSeenRequest] = useState(request);
  if (seenRequest !== request) {
    setSeenRequest(request);
    setWin({ start: request.start, end: request.end });
  }
  useLayoutEffect(() => {
    winRef.current = { start: request.start, end: request.end };
  }, [request]);

  // Custom: Recharts 3.11.3 has no wheel/drag/pinch zoom (merged on main, not released), so the shared gesture
  // helper drives the window (already coalesced to one update per frame) and every change re-renders the chart.
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    return attachGestures(el, {
      plot: () => ({
        left: MARGIN.left + Y_WIDTH,
        width: el.clientWidth - MARGIN.left - Y_WIDTH - MARGIN.right,
      }),
      ignore: (t) => t instanceof Element && t.closest('.recharts-brush') !== null,
      get: () => winRef.current,
      set: (w) => {
        winRef.current = w;
        setWin(w);
      },
    });
  }, []);

  // Brush indices: last point at or before the start, first point at or after the end.
  const startIndex = Math.max(0, lowerBound(pts, win.start + 1) - 1);
  const endIndex = Math.min(pts.length - 1, lowerBound(pts, win.end));
  const marks = win.end - win.start <= MARKS_SPAN;
  const span = win.end - win.start;
  const ticks = useMemo(
    () => timeTicks(win, Math.max(3, Math.floor((width - Y_WIDTH - MARGIN.right) / 90))),
    [win, width],
  );
  const tick = { fill: colors.muted, fontSize: 12 };

  return (
    <div ref={ref} className="spike-plot" data-testid="plot">
      <ComposedChart
        width={width}
        height={height}
        data={pts}
        margin={MARGIN}
        accessibilityLayer
        title="Glucose, synthetic data"
      >
        <XAxis
          dataKey="t"
          type="number"
          scale="time"
          domain={[win.start, win.end]}
          allowDataOverflow
          ticks={ticks}
          tickFormatter={(t: number) => axisLabel(t, span)}
          tick={tick}
          stroke={colors.border}
        />
        <YAxis
          type="number"
          domain={[series.yMin, series.yMax]}
          ticks={[series.low, series.targetLow, series.targetHigh, series.high]}
          tick={tick}
          stroke={colors.border}
          width={Y_WIDTH}
          interval={0}
        />
        <ReferenceArea
          y1={series.targetLow}
          y2={series.targetHigh}
          fill={colors.band}
          fillOpacity={1}
          stroke="none"
          ifOverflow="hidden"
        />
        <ReferenceLine y={series.low} stroke={colors.low} strokeDasharray="6 4" strokeWidth={1.5} />
        <ReferenceLine
          y={series.high}
          stroke={colors.high}
          strokeDasharray="6 4"
          strokeWidth={1.5}
        />
        {marks ? (
          <Scatter
            dataKey="v"
            isAnimationActive={false}
            shape={(p: unknown) => <Mark {...(p as object)} colors={colors} />}
          />
        ) : (
          <Line
            dataKey="v"
            dot={false}
            stroke={colors.line}
            strokeWidth={2}
            isAnimationActive={false}
          />
        )}
        <Tooltip
          isAnimationActive={false}
          cursor={{ stroke: colors.muted }}
          content={(p) => <TooltipBody {...p} unit={series.unit} />}
        />
        {/* Built in: the Brush selects an index range (drag the handles or the window). */}
        <Brush
          dataKey="t"
          height={BRUSH_HEIGHT}
          startIndex={startIndex}
          endIndex={endIndex}
          travellerWidth={10}
          stroke={colors.muted}
          fill={colors.surface}
          tickFormatter={() => ''}
          onChange={(r) => {
            const a = pts[r.startIndex];
            const b = pts[r.endIndex];
            if (a && b && (r.startIndex !== startIndex || r.endIndex !== endIndex)) {
              winRef.current = { start: a.t, end: b.t };
              setWin(winRef.current);
            }
          }}
        />
      </ComposedChart>
    </div>
  );
}

export const Chart = memo(ChartImpl);
