import { memo, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from 'react';
import {
  Area,
  Brush,
  ComposedChart,
  Line,
  ReferenceArea,
  ReferenceDot,
  ReferenceLine,
  Scatter,
  Tooltip,
  XAxis,
  YAxis,
  useYAxisScale,
  type TooltipContentProps,
} from 'recharts';

import {
  axisLabel,
  DATA_END,
  DATA_START,
  lowerBound,
  MARKS_SPAN,
  shapeOf,
  timeTicks,
  type Point,
  type Range,
  type Series,
  type TimeWindow,
} from '../data';
import { attachGestures } from '../gestures';
import {
  animateWindow,
  areaAlpha,
  nightBands,
  NOW,
  RANGE_DOT_CLASSES,
  RANGE_GLYPH,
  RANGE_LABEL,
  rangeStops,
  TIP_CARD_CLASSES,
  tipModel,
  type Style,
} from '../style';
import type { Colors } from '../theme';
import type { ChartProps } from './types';

const MARGIN = { top: 8, right: 16, bottom: 4, left: 0 };
const Y_WIDTH = 48;
const BRUSH_HEIGHT = 32;
const NIGHTS = nightBands();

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

/** The same card as style.ts tipHtml (used by the canvas libraries), as React. */
function TooltipBody({
  active,
  payload,
  series,
  style,
}: Partial<TooltipContentProps> & { series: Series; style: Style }) {
  const p = payload?.[0]?.payload as Point | undefined;
  const m = p ? tipModel(series.points, lowerBound(series.points, p.t), series.unit) : null;
  if (!active || !m) return null;
  const pill = (
    <span className="inline-flex items-center gap-1 rounded-full border border-border/50 px-2 text-sm">
      <span className={RANGE_DOT_CLASSES[m.range]}>{RANGE_GLYPH[m.range]}</span>
      {RANGE_LABEL[m.range]}
    </span>
  );
  return (
    <div className="spike-tooltip whitespace-nowrap">
      <div className={TIP_CARD_CLASSES[style]}>
        {style === 'clean' ? (
          <>
            <div className="text-muted">{m.time}</div>
            <div className="flex items-center gap-2">
              <span className="font-semibold">
                {m.value} {m.unit}
              </span>
              {pill}
            </div>
          </>
        ) : (
          <>
            <div className="flex items-baseline gap-1">
              <span className="text-2xl font-semibold">{m.value}</span>
              <span className="text-muted">{m.unit}</span>
              <span className={`inline-block text-xl ${m.trend.rotate}`} aria-hidden="true">
                →
              </span>
              <span className="text-sm text-muted">{m.trend.label}</span>
            </div>
            <div className="flex items-center gap-2">
              <span className="text-muted">{m.time}</span>
              {pill}
            </div>
          </>
        )}
      </div>
    </div>
  );
}

/**
 * Fancy: range gradients in user space (hard stops at the thresholds, so the colour follows the y axis, not the
 * path's bounding box) and a glow filter. Rendered inside the chart's SVG; reads the y scale with a Recharts hook.
 */
function RangeDefs({
  id,
  series,
  colors,
  yAxisId,
}: {
  id: string;
  series: Series;
  colors: Colors;
  yAxisId?: string;
}) {
  const y = useYAxisScale(yAxisId);
  if (!y) return null;
  const y1 = y(series.yMax) ?? 0;
  const y2 = y(series.yMin) ?? 0;
  const stops = rangeStops(series);
  const grad = (suffix: string, opacity: (offset: number, range: Range) => number) => (
    <linearGradient
      id={`${id}-${suffix}`}
      gradientUnits="userSpaceOnUse"
      x1={0}
      x2={0}
      y1={y1}
      y2={y2}
    >
      {stops.map((s) => (
        <stop
          key={`${s.range}-${String(s.offset)}`}
          offset={s.offset}
          stopColor={colors.range[s.range]}
          stopOpacity={opacity(s.offset, s.range)}
        />
      ))}
    </linearGradient>
  );
  return (
    <defs>
      {grad('line', () => 1)}
      {grad('area', (o, r) => areaAlpha(o, r, 0.3))}
      <filter id={`${id}-glow`} x="-5%" y="-20%" width="110%" height="140%">
        <feGaussianBlur stdDeviation={3} result="blur" />
        <feMerge>
          <feMergeNode in="blur" />
          <feMergeNode in="SourceGraphic" />
        </feMerge>
      </filter>
    </defs>
  );
}

function ChartImpl({ series, colors, request, onWindowChange, width, height, style }: ChartProps) {
  const ref = useRef<HTMLDivElement>(null);
  const [win, setWin] = useState<TimeWindow>(request);
  const winRef = useRef(win);
  const id = useId().replace(/:/g, '');
  const fancy = style === 'fancy';
  const pts = series.points;
  const last = pts[pts.length - 1];

  // The window is read by the gesture handler between renders, so the ref is written only where a window comes
  // from (gesture, Brush, preset request), never from a render or a passive effect that could lag behind.
  useEffect(() => {
    onWindowChange(win);
  }, [win, onWindowChange]);

  // Preset / reset from the page. The page only makes a new request object on a click. Fancy: eased with our
  // own rAF loop (Recharts animates paths on data change, not axis domains); off under reduced motion.
  const styleRef = useRef(style);
  // User input (gestures, Brush) stops a running preset transition.
  const cancelAnim = useRef<() => void>(() => undefined);
  useLayoutEffect(() => {
    styleRef.current = style;
  }, [style]);
  useLayoutEffect(() => {
    const to = { start: request.start, end: request.end };
    const apply = (w: TimeWindow) => {
      winRef.current = w;
      setWin(w);
    };
    cancelAnim.current();
    if (styleRef.current === 'fancy') cancelAnim.current = animateWindow(winRef.current, to, apply);
    else apply(to);
    return () => {
      cancelAnim.current();
    };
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
        cancelAnim.current();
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
  const panorama = useMemo(
    () => (
      <ComposedChart data={pts}>
        <RangeDefs id={`${id}-pano`} series={series} colors={colors} yAxisId="pano" />
        {/* Own axis ids and a full-range x axis: the panorama shares the parent chart's axis state in 3.11, so with
            the default ids it follows (or overrides) the main chart's zoomed window. */}
        <XAxis xAxisId="pano" dataKey="t" type="number" domain={[DATA_START, DATA_END]} hide />
        <YAxis
          yAxisId="pano"
          hide
          width={0}
          tick={false}
          axisLine={false}
          domain={[series.yMin, series.yMax]}
        />
        <Area
          xAxisId="pano"
          yAxisId="pano"
          dataKey="v"
          stroke={`url(#${id}-pano-line)`}
          fill={`url(#${id}-pano-area)`}
          fillOpacity={1}
          baseValue={series.yMin}
          isAnimationActive={false}
          activeDot={false}
        />
      </ComposedChart>
    ),
    [pts, id, series, colors],
  );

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
        {fancy && <RangeDefs id={id} series={series} colors={colors} />}
        <XAxis
          dataKey="t"
          type="number"
          scale="time"
          domain={[win.start, win.end]}
          allowDataOverflow
          ticks={ticks}
          tickFormatter={(t: number) => axisLabel(t, span)}
          tick={tick}
          tickLine={false}
          stroke={colors.border}
        />
        <YAxis
          type="number"
          domain={[series.yMin, series.yMax]}
          ticks={[series.low, series.targetLow, series.targetHigh, series.high]}
          tick={tick}
          tickLine={false}
          axisLine={false}
          width={Y_WIDTH}
          interval={0}
        />
        {fancy &&
          NIGHTS.map((n) => (
            <ReferenceArea
              key={n.start}
              x1={n.start}
              x2={n.end}
              fill={colors.night}
              fillOpacity={1}
              stroke="none"
              ifOverflow="hidden"
            />
          ))}
        <ReferenceArea
          y1={series.targetLow}
          y2={series.targetHigh}
          fill={colors.band}
          fillOpacity={1}
          stroke="none"
          ifOverflow="hidden"
        />
        <ReferenceLine y={series.low} stroke={colors.low} strokeDasharray="4 4" strokeWidth={1.5} />
        <ReferenceLine
          y={series.high}
          stroke={colors.high}
          strokeDasharray="4 4"
          strokeWidth={1.5}
        />
        {fancy && (
          <ReferenceLine x={NOW} stroke={colors.muted} strokeDasharray="2 3" strokeWidth={1.5} />
        )}
        {fancy && !marks && (
          <Area
            dataKey="v"
            type="monotone"
            stroke="none"
            fill={`url(#${id}-area)`}
            fillOpacity={1}
            baseValue={series.yMin}
            isAnimationActive={false}
            activeDot={false}
          />
        )}
        {marks ? (
          <Scatter
            dataKey="v"
            isAnimationActive={false}
            shape={(p: unknown) => <Mark {...(p as object)} colors={colors} />}
          />
        ) : (
          <Line
            dataKey="v"
            type={fancy ? 'monotone' : 'linear'}
            dot={false}
            stroke={fancy ? `url(#${id}-line)` : colors.accent}
            strokeWidth={2}
            filter={fancy ? `url(#${id}-glow)` : undefined}
            isAnimationActive={false}
          />
        )}
        {fancy && last && (
          // Pulsing latest reading: an SVG ring with a CSS animation (spike.css), off under reduced motion.
          <ReferenceDot
            x={last.t}
            y={last.v}
            ifOverflow="discard"
            shape={(p: { cx?: number; cy?: number }) => (
              <g className={RANGE_DOT_CLASSES[last.range]} aria-hidden="true">
                <circle
                  className="spike-pulse-ring"
                  cx={p.cx}
                  cy={p.cy}
                  r={6}
                  fill="currentColor"
                />
                <circle
                  cx={p.cx}
                  cy={p.cy}
                  r={6}
                  fill="currentColor"
                  stroke="var(--color-surface-raised)"
                  strokeWidth={2}
                />
              </g>
            )}
          />
        )}
        <Tooltip
          // Fancy: the built-in tooltip move animation.
          isAnimationActive={fancy}
          animationDuration={200}
          cursor={{ stroke: colors.muted, strokeDasharray: '4 4' }}
          content={(p) => <TooltipBody {...p} series={series} style={style} />}
        />
        {/* Built in: the Brush selects an index range (drag the handles or the window). */}
        <Brush
          dataKey="t"
          height={BRUSH_HEIGHT}
          startIndex={startIndex}
          endIndex={endIndex}
          travellerWidth={10}
          stroke={fancy ? colors.accent : colors.muted}
          fill={colors.surface}
          tickFormatter={() => ''}
          {...(fancy
            ? {
                traveller: (t: { x: number; y: number; width: number; height: number }) => (
                  <rect
                    x={t.x}
                    y={t.y + t.height * 0.2}
                    width={t.width}
                    height={t.height * 0.6}
                    rx={t.width / 2}
                    fill={colors.accent}
                    stroke={colors.surface}
                  />
                ),
                // Fancy: an overview in the Brush (built-in panorama), area coloured by range.
                children: panorama,
              }
            : {})}
          onChange={(r) => {
            const a = pts[r.startIndex];
            const b = pts[r.endIndex];
            if (a && b && (r.startIndex !== startIndex || r.endIndex !== endIndex)) {
              cancelAnim.current();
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
