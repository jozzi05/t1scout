import type uPlot from 'uplot';
import { describe, expect, test } from 'vitest';

import { DEFAULT_THRESHOLDS, type GlucoseUnit } from '../../glucose/format';
import type { ChartTheme } from '../Chart/theme';
import {
  overviewOptions,
  plotOptions,
  readingText,
  thresholdLabel,
  timeLabel,
  tooltipCard,
  tooltipPlace,
  TOOLTIP_TEST_ID,
  type PlotModel,
} from './plotOptions';

const T0 = new Date(2026, 4, 10, 12).getTime();
const MIN = 60_000;
/** The option functions under test never read the plot instance. */
const NO_PLOT = undefined as unknown as uPlot;

/** Colours as the resolver returns them; the builders must use these and never their own. */
const theme: ChartTheme = {
  surface: 'rgba(1, 1, 1, 1)',
  surfaceRaised: 'rgba(2, 2, 2, 1)',
  onSurface: 'rgba(3, 3, 3, 1)',
  muted: 'rgba(4, 4, 4, 1)',
  border: 'rgba(5, 5, 5, 1)',
  primary: 'rgba(6, 6, 6, 1)',
  accent: 'rgba(7, 7, 7, 1)',
  range: {
    'urgent-low': 'rgba(8, 8, 8, 1)',
    low: 'rgba(9, 9, 9, 1)',
    'in-range': 'rgba(10, 10, 10, 1)',
    high: 'rgba(11, 11, 11, 1)',
    'urgent-high': 'rgba(12, 12, 12, 1)',
  },
  fontFamily: 'Inter',
  fontSize: 14,
  reducedMotion: false,
  forcedColors: false,
};

function model(unit: GlucoseUnit = 'mg/dL', locale = 'en'): PlotModel {
  return {
    loaded: { start: T0, end: T0 + 15 * MIN },
    data: [
      [T0, T0 + 5 * MIN, T0 + 10 * MIN],
      [120, null, 50],
    ],
    points: [
      { id: 'a', at: T0, y: 120, range: 'in-range' },
      { id: 'b', at: T0 + 10 * MIN, y: 50, range: 'urgent-low' },
    ],
    pointAts: [T0, T0 + 10 * MIN],
    runs: [],
    readingsByAt: new Map([
      [T0, { id: 'a', at: T0, mgdl: 120 }],
      [T0 + 10 * MIN, { id: 'b', at: T0 + 10 * MIN, mgdl: 50 }],
    ]),
    treatments: [
      { id: 't', at: T0 + MIN, carbs: 30, insulin: 2, notes: '<b>Lunch</b>' },
      { id: 'far', at: T0 + 12 * MIN, carbs: 10 },
    ],
    nights: [],
    thresholds: DEFAULT_THRESHOLDS,
    scaleMax: 300,
    unit,
    locale,
    text: {
      unit: unit === 'mmol/L' ? 'mmol/L' : 'mg/dL',
      range: {
        'urgent-low': 'urgent low',
        low: 'low',
        'in-range': 'in range',
        high: 'high',
        'urgent-high': 'urgent high',
      },
      belowRange: 'below the sensor range',
      aboveRange: 'above the sensor range',
      carbs: (grams) => `Carbs: ${String(grams)} g`,
      insulin: (units) => `Insulin: ${String(units)} U`,
    },
  };
}

function options(unit: GlucoseUnit = 'mg/dL', locale = 'en'): uPlot.Options {
  const current = model(unit, locale);
  return plotOptions({
    live: () => ({ model: current, theme }),
    width: 600,
    height: 300,
    view: current.loaded,
    hooks: {},
  });
}

/** The y axis' tick labels for the threshold splits. */
function yLabels(opts: uPlot.Options): unknown {
  const axis = opts.axes?.[1];
  const splits = axis?.splits;
  const values = axis?.values;
  if (typeof splits !== 'function' || typeof values !== 'function') {
    throw new Error('y axis without split and value functions');
  }
  const u = NO_PLOT;
  const at = splits(u, 1, 40, 300, 0, 0);
  return { at, labels: values(u, at, 1, 0, 0) };
}

/** Every string in the options (functions skipped): no colour may be written here. */
function strings(value: unknown): string[] {
  if (typeof value === 'string') {
    return [value];
  }
  if (Array.isArray(value)) {
    return value.flatMap(strings);
  }
  if (value && typeof value === 'object') {
    return Object.values(value).flatMap(strings);
  }
  return [];
}

/** A plot whose canvas measures 7 px per character and maps the loaded range onto 0–600 px. */
const MEASURING_PLOT = {
  width: 600,
  bbox: { left: 0, top: 0, width: 600, height: 300 },
  ctx: {
    font: '',
    save: () => undefined,
    restore: () => undefined,
    measureText: (text: string) => ({ width: text.length * 7 }),
  },
  valToPos: (at: number) => ((at - T0) / (15 * MIN)) * 600,
} as unknown as uPlot;

/** The time axis label and spacing functions. */
function timeAxis(opts: uPlot.Options) {
  const axis = opts.axes?.[0];
  const values = axis?.values;
  const space = axis?.space;
  if (typeof values !== 'function' || typeof space !== 'function') {
    throw new Error('time axis without value and space functions');
  }
  return {
    labels: (splits: number[]) => values(MEASURING_PLOT, splits, 0, 0, 0),
    space: () => space(MEASURING_PLOT, 0, 0, 0, 0),
  };
}

describe('plotOptions', () => {
  test('turns off uPlot drag-to-zoom, double-click reset, hover points and gap spanning', () => {
    const opts = options();
    expect(opts.cursor?.drag).toEqual({ x: false, y: false, setScale: false });
    const dblclick = opts.cursor?.bind?.dblclick;
    expect(dblclick?.(NO_PLOT, document.body, () => null)).toBeNull();
    expect(opts.cursor?.points?.show).toBe(false);
    expect(opts.series[1]?.spanGaps).toBe(false);
    expect(opts.scales?.x).toMatchObject({ time: true, min: T0, max: T0 + 15 * MIN });
    expect(opts.ms).toBe(1);
  });

  test('the overview has no uPlot cursor or drag-select', () => {
    const current = model();
    const opts = overviewOptions({
      live: () => ({ model: current, theme }),
      width: 600,
      hooks: {},
    });
    expect(opts.cursor?.show).toBe(false);
    expect(opts.cursor?.drag).toEqual({ x: false, y: false, setScale: false });
    expect(opts.scales?.x).toMatchObject({ min: T0, max: T0 + 15 * MIN });
  });

  test('the y axis labels only the thresholds, in mg/dL', () => {
    expect(yLabels(options())).toEqual({
      at: [55, 80, 180, 260],
      labels: ['55', '80', '180', '260'],
    });
  });

  test('the y axis labels the thresholds in mmol/L with the locale decimal sign', () => {
    expect(yLabels(options('mmol/L', 'pl'))).toEqual({
      at: [55, 80, 180, 260],
      labels: ['3,1', '4,4', '10,0', '14,4'],
    });
  });

  test('the axes take their colour and font from the theme, and no option holds a colour of its own', () => {
    const opts = options();
    const stroke = opts.axes?.[0]?.stroke;
    expect(typeof stroke === 'function' ? stroke(NO_PLOT, 0) : stroke).toBe(theme.muted);
    expect(opts.axes?.[0]?.font).toBe('14px Inter');
    const colours = strings(opts).filter((text) => /#[\da-f]{3}|rgb|hsl|oklch/i.test(text));
    expect(colours).toEqual([]);
  });

  test('thresholdLabel and timeLabel format for the locale', () => {
    expect(thresholdLabel(180, 'mmol/L', 'en')).toBe('10.0');
    expect(thresholdLabel(180, 'mg/dL', 'pl')).toBe('180');
    expect(timeLabel(new Date(2026, 4, 11, 0, 0).getTime(), 'en')).toBe('Mon, May 11');
    expect(timeLabel(new Date(2026, 4, 11, 13, 30).getTime(), 'en')).toBe('01:30 PM');
  });

  test('readingText names the value, unit and range, or the sensor limit', () => {
    const current = model();
    expect(readingText({ id: 'a', at: T0, mgdl: 120 }, current, 'in-range')).toBe(
      '120 mg/dL, in range',
    );
    expect(readingText({ id: 'a', at: T0, mgdl: 118 }, model('mmol/L', 'en'), 'in-range')).toBe(
      '6.5 mmol/L, in range',
    );
    expect(readingText({ id: 'b', at: T0, mgdl: 39 }, current, undefined)).toBe(
      'below the sensor range',
    );
    expect(readingText({ id: 'c', at: T0, mgdl: null }, current, undefined)).toBeNull();
  });

  test('the tooltip card is DOM text with classes: reading, nearby treatments, note as text', () => {
    const card = tooltipCard(model(), T0, 2 * MIN);
    expect(card?.dataset.testid).toBe(TOOLTIP_TEST_ID);
    expect([...(card?.children ?? [])].map((line) => line.textContent)).toEqual([
      new Intl.DateTimeFormat('en', {
        weekday: 'short',
        day: 'numeric',
        month: 'short',
        hour: '2-digit',
        minute: '2-digit',
      }).format(T0),
      '120 mg/dL, in range',
      'Carbs: 30 g',
      'Insulin: 2 U',
      '<b>Lunch</b>',
    ]);
    // The note is text, not markup, and nothing is styled inline (the CSP blocks style attributes).
    expect(card?.outerHTML).not.toContain('<b>');
    expect(card?.outerHTML).not.toContain('style=');
  });

  test('no tooltip where there is neither a reading nor a treatment', () => {
    expect(tooltipCard(model(), T0 + 5 * MIN, MIN)).toBeNull();
  });
});

describe('time axis labels', () => {
  test('a label cut off at the left or right edge of the chart is left out', () => {
    const middle = T0 + 7.5 * MIN;
    expect(timeAxis(options()).labels([T0, middle, T0 + 15 * MIN])).toEqual([
      '',
      timeLabel(middle, 'en'),
      '',
    ]);
  });

  test('labels are spaced by the widest label plus two characters of the font size', () => {
    const widest = Math.max(
      timeLabel(new Date(2026, 11, 30).getTime(), 'en').length,
      timeLabel(new Date(2026, 11, 30, 22).getTime(), 'en').length,
    );
    expect(timeAxis(options()).space()).toBe(widest * 7 + 2 * theme.fontSize);
  });
});

describe('tooltipPlace', () => {
  const card = { width: 100, height: 60 };
  const host = { width: 400, bottom: 300 };

  test('goes to the right of the reading when it fits, centred on it vertically', () => {
    expect(tooltipPlace(100, 150, card, host)).toEqual({ x: 112, y: 120 });
  });

  test('goes to the left of the reading when only that side fits', () => {
    expect(tooltipPlace(350, 150, card, host)).toEqual({ x: 238, y: 120 });
  });

  test('stays inside the host vertically beside a reading near the top or bottom', () => {
    expect(tooltipPlace(100, 10, card, host)).toEqual({ x: 112, y: 0 });
    expect(tooltipPlace(100, 295, card, host)).toEqual({ x: 112, y: 240 });
  });

  test('goes above the reading, inside the host, when neither side fits', () => {
    const narrow = { width: 180, bottom: 300 };
    const wide = { width: 150, height: 60 };
    expect(tooltipPlace(90, 150, card, narrow)).toEqual({ x: 40, y: 78 });
    expect(tooltipPlace(20, 150, wide, narrow)).toEqual({ x: 0, y: 78 });
    expect(tooltipPlace(160, 150, wide, narrow)).toEqual({ x: 30, y: 78 });
  });

  test('goes below the reading when there is no room above, still inside the host', () => {
    const narrow = { width: 180, bottom: 300 };
    expect(tooltipPlace(90, 40, card, narrow)).toEqual({ x: 40, y: 52 });
    expect(tooltipPlace(90, 40, card, { width: 180, bottom: 90 })).toEqual({ x: 40, y: 30 });
  });
});
