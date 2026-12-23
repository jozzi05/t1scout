// What each library does for the interactions on this page. Shown under each chart and summarised in RESULTS.md.
export type Lib = 'echarts' | 'uplot' | 'recharts';

export interface LibNotes {
  name: string;
  builtIn: string[];
  custom: string[];
  missing: string[];
}

export const NOTES: Record<Lib, LibNotes> = {
  echarts: {
    name: 'Apache ECharts 6.1 (canvas)',
    builtIn: [
      'Wheel zoom, drag pan, pinch zoom and one-finger pan (dataZoom "inside")',
      'Range slider with a mini chart (dataZoom "slider"); brushSelect turned off so a drag on the window moves it',
      'Hover and tap tooltip (trigger "axis"), crosshair line',
      'LTTB downsampling of the line at wide zoom',
      'Target band (markArea) and threshold lines (markLine)',
      'Generated chart description for screen readers (aria component)',
    ],
    custom: [
      'Switching line ↔ shaped marks at ≤ 3 h (listen to "datazoom", swap series)',
      'Theme: canvas needs concrete colours, so tokens are resolved and the chart is rebuilt on theme change',
      'Tooltip text only (no coloured markers: they use inline style="" and break the CSP)',
    ],
    missing: [
      'No keyboard zoom/pan on the chart itself (the page buttons cover it)',
      'Tooltip is not reachable by keyboard',
      'On touch the tooltip stays open after tapping outside the chart (needs custom hide code)',
    ],
  },
  uplot: {
    name: 'uPlot 1.6 (canvas)',
    builtIn: [
      'Hover tooltip data (cursor index, crosshair, point highlight)',
      'Spline paths (fancy), select box reused as the slider window',
      'Drag-to-select zoom on x (turned off here: conflicts with drag to pan)',
      'Fast redraw of all 4032 points (no downsampling needed)',
    ],
    custom: [
      'Wheel zoom, drag pan, pinch zoom (shared gestures.ts, like uPlot’s zoom-wheel/zoom-touch examples)',
      'Tooltip card (a div positioned in the setCursor hook, kept inside the chart)',
      'Range slider (uplot-ranger.ts, adapted from uPlot’s zoom-ranger-grips demo): overview chart, window, grips, shading, touch',
      'Gradient fills and glow from resolved tokens (canvas)',
      'Target band, threshold lines and shaped marks (canvas draw hooks)',
      'Time axis ticks and labels',
    ],
    missing: [
      'No animations of its own (initial draw, transitions, tooltip moves)',
      'No keyboard support, no ARIA: the canvas is invisible to screen readers',
      'Tap tooltip only through the browser’s emulated mouse events',
    ],
  },
  recharts: {
    name: 'Recharts 3.11.3 (SVG)',
    builtIn: [
      'Brush: drag its handles or window to pick the visible range',
      'Hover and tap tooltip, cursor line',
      'Keyboard: arrow keys move the tooltip (accessibilityLayer)',
      'Target band (ReferenceArea), threshold lines (ReferenceLine), shaped marks (Scatter shape)',
    ],
    custom: [
      'Wheel zoom, drag pan, pinch zoom (shared gestures.ts), re-rendering through React on every frame',
      'Mapping the window to Brush indices',
    ],
    missing: [
      'Zoom and pan (ZoomAndPan, useZoom, Brush zoom mode) are on Recharts main but in no published release yet',
      'No downsampling: the 14 d view renders all 4032 points as SVG',
    ],
  },
};

// The fancy style (?style=fancy) per library: how each item was done.
export type How = 'Built in' | 'Partly built in' | 'Custom' | 'Not possible';
export const FANCY_ITEMS = [
  'Range-coloured line + fading area',
  'Smooth line',
  'Glow',
  'Pulsing latest reading',
  'Night shading + now marker',
  'Frosted tooltip (value, unit, trend, time, range pill)',
  'Slider with time-in-range overview',
  'Animations (first draw, preset transitions, tooltip moves)',
] as const;
export type FancyItem = (typeof FANCY_ITEMS)[number];

export const FANCY: Record<Lib, Record<FancyItem, { kind: How; how: string }>> = {
  echarts: {
    'Range-coloured line + fading area': {
      kind: 'Partly built in',
      how: 'line: visualMap pieces; area: our gradient in pixels (global LinearGradient), because the visualMap colours would paint low colours under every reading',
    },
    'Smooth line': { kind: 'Built in', how: 'smooth: true' },
    Glow: { kind: 'Built in', how: 'lineStyle.shadowBlur' },
    'Pulsing latest reading': {
      kind: 'Built in',
      how: 'effectScatter ripple on its own canvas layer (zlevel); a still dot under reduced motion',
    },
    'Night shading + now marker': { kind: 'Built in', how: 'markArea and markLine' },
    'Frosted tooltip (value, unit, trend, time, range pill)': {
      kind: 'Partly built in',
      how: 'tooltip, confine and move animation built in; the card is our HTML (shared with uPlot)',
    },
    'Slider with time-in-range overview': {
      kind: 'Partly built in',
      how: 'dataZoom styling (rounded, handle icon, filler); overview line range-coloured only approximately (gradient relative to the line, not the axis); no time-in-range strip',
    },
    'Animations (first draw, preset transitions, tooltip moves)': {
      kind: 'Built in',
      how: 'animation on (animationDurationUpdate, tooltip transitionDuration, axisPointer animation), off under reduced motion; 0 lines of easing code',
    },
  },
  uplot: {
    'Range-coloured line + fading area': {
      kind: 'Custom',
      how: 'canvas gradients with hard stops from resolved tokens (stroke/fill functions, ~25 lines)',
    },
    'Smooth line': { kind: 'Built in', how: 'uPlot.paths.spline()' },
    Glow: {
      kind: 'Custom',
      how: 'draw hook strokes the cached path again with a canvas shadow (uses the internal _paths)',
    },
    'Pulsing latest reading': {
      kind: 'Custom',
      how: 'DOM dot moved in the draw hook + CSS animation (~10 lines + CSS)',
    },
    'Night shading + now marker': { kind: 'Custom', how: 'drawClear / draw hooks (~20 lines)' },
    'Frosted tooltip (value, unit, trend, time, range pill)': {
      kind: 'Custom',
      how: 'card div from setCursor, clamped to the chart by our code',
    },
    'Slider with time-in-range overview': {
      kind: 'Custom',
      how: 'our uPlot slider: range-coloured overview, time-in-range strip, glassy window, pill grips (CSS)',
    },
    'Animations (first draw, preset transitions, tooltip moves)': {
      kind: 'Custom',
      how: 'preset transitions only: our rAF easing (animateWindow, ~20 lines); no first-draw or tooltip-move animation',
    },
  },
  recharts: {
    'Range-coloured line + fading area': {
      kind: 'Built in',
      how: 'SVG linearGradient defs (hard stops, fading stop opacity) in user space via useYAxisScale (~40 lines JSX)',
    },
    'Smooth line': { kind: 'Built in', how: 'type="monotone"' },
    Glow: { kind: 'Built in', how: 'SVG filter (feGaussianBlur + feMerge)' },
    'Pulsing latest reading': {
      kind: 'Partly built in',
      how: 'ReferenceDot with our shape + CSS animation',
    },
    'Night shading + now marker': { kind: 'Built in', how: 'ReferenceArea and ReferenceLine' },
    'Frosted tooltip (value, unit, trend, time, range pill)': {
      kind: 'Partly built in',
      how: 'Tooltip content component (our card) with the built-in position and move animation',
    },
    'Slider with time-in-range overview': {
      kind: 'Partly built in',
      how: 'Brush panorama (needs its own full-range XAxis, else it follows the zoomed window) and custom traveller shape; the window fill is fixed (stroke colour, 20 %), no strip',
    },
    'Animations (first draw, preset transitions, tooltip moves)': {
      kind: 'Partly built in',
      how: 'tooltip moves built in; preset transitions use our rAF easing (~20 lines, shared); first-draw animation off: it restarts on every pan frame',
    },
  },
};

/** Fancy bits that break docs/process/review-frontend.md data-graphics rules, or need care. */
export const RULE_BREAKS = [
  'Range colour on the line and area is colour-only encoding at 24 h / 14 d. Mitigation kept: the band and dashed thresholds stay, shaped marks at ≤ 3 h, the tooltip shows a shape glyph and a text label.',
  'The time-in-range strip and the range-coloured overview are colour-only (no shapes, no labels).',
  'The range-coloured area reaches down to the axis minimum, so it is kept transparent below the target range: otherwise it shows low colours under in-range readings.',
  'Trend in the fancy tooltip: the arrow is drawn by rotation only, so the word (rising, falling…) is shown next to it.',
  'The sliders (ECharts canvas, uPlot divs, Recharts SVG) are invisible to assistive technology: no role, no value text, no keyboard. Production needs a catalog slider component (role="slider", aria-valuetext).',
  'The fancy slider window and grips use primary at reduced alpha over the overview: their 3:1 non-text contrast is not checked.',
  'Night shading has no label or legend: its meaning is by colour alone.',
  'Frosted tooltip: the text sits on 70 % surface + blur, so its contrast depends on what is behind it (not guaranteed 4.5:1).',
  'Glow and the fading area lower the line’s contrast against the target band.',
  'Motion: the pulse ripple and transitions are off under prefers-reduced-motion (read when the chart is built; production must listen for changes); the ripple is also off under forced colours, the dot stays. The canvas charts (ECharts, uPlot) ignore forced colours entirely, in both styles.',
];
