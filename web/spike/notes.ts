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
      'Range slider with a mini chart (dataZoom "slider")',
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
      'Drag-to-select zoom on x (turned off here: conflicts with drag to pan)',
      'Fast redraw of all 4032 points (no downsampling needed)',
    ],
    custom: [
      'Wheel zoom, drag pan, pinch zoom (shared gestures.ts, like uPlot’s zoom-wheel/zoom-touch examples)',
      'Tooltip box (a div positioned in the setCursor hook)',
      'Target band, threshold lines and shaped marks (canvas draw hooks)',
      'Time axis ticks and labels',
    ],
    missing: [
      'No range slider / overview',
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
