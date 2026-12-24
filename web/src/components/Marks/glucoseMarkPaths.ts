import type { GlucoseRange } from '../../glucose/format';

/**
 * Shape geometry for glucose ranges and treatment markers, in a 20×20 box. One source for the HTML marks
 * (`GlucoseValue`, the chart legend: `<path d>`) and the chart's canvas symbols (ECharts `path://`), so a
 * shape always means the same thing wherever it appears.
 */
export interface MarkPath {
  d: string;
  /** Drawn as an outline (stroke, no fill) instead of a filled shape. */
  outlined: boolean;
}

export const RANGE_MARK_PATHS: Record<GlucoseRange, MarkPath> = {
  // Filled down triangle over a bar.
  'urgent-low': {
    d: 'M10 13L3 3H17Z M4 15H16A1 1 0 0 1 17 16V16.5A1 1 0 0 1 16 17.5H4A1 1 0 0 1 3 16.5V16A1 1 0 0 1 4 15Z',
    outlined: false,
  },
  // Outlined down triangle.
  low: { d: 'M10 15L3 5H17Z', outlined: true },
  // Filled circle.
  'in-range': { d: 'M5 10A5 5 0 1 0 15 10A5 5 0 1 0 5 10Z', outlined: false },
  // Outlined up triangle.
  high: { d: 'M10 5L3 15H17Z', outlined: true },
  // Bar over a filled up triangle.
  'urgent-high': {
    d: 'M4 2.5H16A1 1 0 0 1 17 3.5V4A1 1 0 0 1 16 5H4A1 1 0 0 1 3 4V3.5A1 1 0 0 1 4 2.5Z M10 7L3 17H17Z',
    outlined: false,
  },
};

/** Treatment lane rows, top to bottom. */
export const TREATMENT_MARKS = ['carbs', 'insulin', 'note'] as const;
export type TreatmentMark = (typeof TREATMENT_MARKS)[number];

export const TREATMENT_MARK_PATHS: Record<TreatmentMark, MarkPath> = {
  // Filled square.
  carbs: { d: 'M3 3H17V17H3Z', outlined: false },
  // Filled upright bar.
  insulin: { d: 'M7 2H13V18H7Z', outlined: false },
  // Ring.
  note: { d: 'M3 10A7 7 0 1 0 17 10A7 7 0 1 0 3 10Z', outlined: true },
};
