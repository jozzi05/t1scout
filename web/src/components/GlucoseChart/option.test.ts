import { describe, expect, test } from 'vitest';

import { DEFAULT_THRESHOLDS } from '../../glucose/format';
import type { ChartTheme } from '../EChart/theme';
import type { ChartReading, ChartTreatment } from './model';
import {
  buildGlucoseOption,
  marksUpdate,
  thresholdLabel,
  timeLabel,
  tooltipElement,
  TOOLTIP_TEST_ID,
  type ChartText,
  type GlucoseOptionInput,
} from './option';

const theme: ChartTheme = {
  surface: 'rgba(255, 255, 255, 1)',
  surfaceRaised: 'rgba(250, 250, 250, 1)',
  onSurface: 'rgba(0, 0, 0, 1)',
  muted: 'rgba(80, 80, 80, 1)',
  border: 'rgba(200, 200, 200, 1)',
  primary: 'rgba(0, 0, 255, 1)',
  accent: 'rgba(128, 0, 128, 1)',
  range: {
    'urgent-low': 'rgba(150, 0, 0, 1)',
    low: 'rgba(200, 80, 0, 1)',
    'in-range': 'rgba(0, 128, 0, 1)',
    high: 'rgba(160, 120, 0, 1)',
    'urgent-high': 'rgba(200, 0, 150, 1)',
  },
  fontFamily: 'sans-serif',
  fontSize: 14,
  reducedMotion: false,
  forcedColors: false,
};

const text: ChartText = {
  unit: 'mg/dL',
  range: {
    'urgent-low': 'urgent low',
    low: 'low',
    'in-range': 'in range',
    high: 'high',
    'urgent-high': 'urgent high',
  },
  belowRange: 'Below sensor range (LOW)',
  aboveRange: 'Above sensor range (HIGH)',
  carbs: (grams) => `Carbs: ${String(grams)} g`,
  insulin: (units) => `Insulin: ${String(units)} U`,
};

const readings: ChartReading[] = [
  { id: 'a', at: 1_000, mgdl: 120 },
  { id: 'b', at: 2_000, mgdl: 39 },
];
const treatments: ChartTreatment[] = [{ id: 't', at: 1_500, carbs: 30, notes: '<b>x</b>' }];

const input: GlucoseOptionInput = {
  loaded: { start: 0, end: 3_000 },
  view: { start: 500, end: 2_500 },
  points: [
    { id: 'a', at: 1_000, y: 120, range: 'in-range' },
    { id: 'b', at: 2_000, y: 40, range: 'urgent-low' },
  ],
  line: [
    [1_000, 120],
    [2_000, 40],
  ],
  runs: [{ start: 1_000, end: 2_000, range: 'in-range' }],
  readingsByAt: new Map(readings.map((item) => [item.at, item])),
  treatments,
  unit: 'mg/dL',
  thresholds: DEFAULT_THRESHOLDS,
  locale: 'en',
  text,
};

describe('buildGlucoseOption', () => {
  const option = buildGlucoseOption(input, theme);

  test('both zooms start on the requested window, filter weakly and stop at 30 minutes', () => {
    expect(option.dataZoom).toMatchObject([
      {
        id: 'zoom-inside',
        startValue: 500,
        endValue: 2_500,
        filterMode: 'weakFilter',
        minValueSpan: 1_800_000,
      },
      {
        id: 'zoom-slider',
        startValue: 500,
        endValue: 2_500,
        filterMode: 'weakFilter',
        minValueSpan: 1_800_000,
      },
    ]);
  });

  test('the glucose line keeps lows and highs when sampled', () => {
    expect(option.series).toMatchObject([
      { id: 'glucose-line', sampling: 'minmax' },
      { id: 'glucose-marks' },
      { id: 'treatments' },
      { id: 'overview-line' },
      { id: 'tir-strip' },
    ]);
  });

  test('the glucose axis is named by the unit', () => {
    expect(option.yAxis).toMatchObject([{ id: 'glucose', name: 'mg/dL' }, {}, {}]);
    const mmol = buildGlucoseOption(
      { ...input, unit: 'mmol/L', text: { ...text, unit: 'mmol/L' } },
      theme,
    );
    expect(mmol.yAxis).toMatchObject([{ id: 'glucose', name: 'mmol/L' }, {}, {}]);
  });

  test('visual maps are hidden and colour only the overview line and the strip', () => {
    expect(option.visualMap).toMatchObject([
      { id: 'overview-range', show: false, seriesIndex: 3 },
      { id: 'strip-range', show: false, seriesIndex: 4 },
    ]);
  });

  test('treatments sit on the lane axes, not on the glucose scale', () => {
    expect(option.series).toMatchObject([
      { id: 'glucose-line', xAxisIndex: 0, yAxisIndex: 0 },
      { id: 'glucose-marks', xAxisIndex: 0, yAxisIndex: 0 },
      { id: 'treatments', xAxisIndex: 1, yAxisIndex: 1 },
      {},
      {},
    ]);
    expect(option.yAxis).toMatchObject([{}, { id: 'lane-rows', type: 'category' }, {}]);
  });

  test('animation is off when reduced motion is requested', () => {
    expect(buildGlucoseOption(input, { ...theme, reducedMotion: true }).animation).toBe(false);
  });
});

describe('marksUpdate', () => {
  test('marks hide the line and draw each reading as its range shape', () => {
    const update = marksUpdate(input.points, theme, true);
    expect(update.series).toMatchObject([
      { id: 'glucose-line', lineStyle: { opacity: 0 } },
      {
        id: 'glucose-marks',
        data: [
          { value: [1_000, 120], itemStyle: { color: theme.range['in-range'] } },
          { value: [2_000, 40], itemStyle: { color: theme.range['urgent-low'] } },
        ],
      },
    ]);
  });

  test('without room for marks the line shows and no marks are drawn', () => {
    expect(marksUpdate(input.points, theme, false).series).toMatchObject([
      { id: 'glucose-line', lineStyle: { opacity: 1 } },
      { id: 'glucose-marks', data: [] },
    ]);
  });
});

describe('labels', () => {
  test('thresholdLabel uses the display unit', () => {
    expect(thresholdLabel(180, 'mg/dL', 'en')).toBe('180');
    expect(thresholdLabel(180, 'mmol/L', 'pl')).toBe('10,0');
  });

  test('timeLabel shows the date at local midnight and the time otherwise', () => {
    expect(timeLabel(new Date(2026, 11, 21).getTime(), 'en')).toBe('Mon, Dec 21');
    expect(timeLabel(new Date(2026, 11, 21, 14, 30).getTime(), 'en')).toBe('02:30 PM');
  });
});

describe('tooltipElement', () => {
  test('builds text nodes only: readings, sensor range words, treatments and notes as text', () => {
    const element = tooltipElement(
      [
        { seriesId: 'glucose-line', value: [2_000, 40] },
        { seriesId: 'treatments', name: 't', value: [1_500, 'carbs'] },
      ],
      input,
    );
    expect(element).toBeInstanceOf(HTMLElement);
    const card = element as HTMLElement;
    expect(card.dataset.testid).toBe(TOOLTIP_TEST_ID);
    expect(Array.from(card.children, (child) => child.textContent).slice(1)).toEqual([
      'Below sensor range (LOW)',
      'Carbs: 30 g',
      '<b>x</b>',
    ]);
    expect(card.innerHTML).not.toContain('style=');
  });

  test('nothing to show gives an empty tooltip', () => {
    expect(tooltipElement([{ seriesId: 'glucose-line', value: [2_500, null] }], input)).toBe('');
  });
});
