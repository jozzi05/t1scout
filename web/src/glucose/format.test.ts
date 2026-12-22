import { describe, expect, test } from 'vitest';

import {
  classifyGlucose,
  DEFAULT_THRESHOLDS,
  formatDelta,
  MMOL_TO_MGDL,
  readGlucose,
  readMeterGlucose,
  toDisplay,
} from './format';

describe('MMOL_TO_MGDL and DEFAULT_THRESHOLDS', () => {
  test('uses Nightscout constants', () => {
    expect(MMOL_TO_MGDL).toBe(18.01559);
    expect(DEFAULT_THRESHOLDS).toEqual({
      bgLow: 55,
      bgTargetBottom: 80,
      bgTargetTop: 180,
      bgHigh: 260,
    });
  });
});

describe('toDisplay', () => {
  test.each([
    [40, 40],
    [99.5, 100],
    [100, 100],
    [180, 180],
    [181, 181],
    [260, 260],
    [261, 261],
    [400, 400],
  ])('mg/dL rounds %s to %s', (mgdl, expected) => {
    expect(toDisplay(mgdl, 'mg/dL')).toBe(expected);
  });

  test.each([
    [40, 2.2],
    [99.5, 5.5],
    [100, 5.6],
    [180, 10.0],
    [181, 10.0],
    [260, 14.4],
    [261, 14.5],
    [400, 22.2],
    // Near x.x5 boundaries after dividing by 18.01559
    [109, 6.1], // 109 / 18.01559 = 6.0503...
    [118, 6.5], // 118 / 18.01559 = 6.5498...
    [100.887304, 5.6], // exact 5.6
  ])('mmol/L rounds %s to %s', (mgdl, expected) => {
    expect(toDisplay(mgdl, 'mmol/L')).toBe(expected);
  });
});

describe('readGlucose', () => {
  test.each([
    [40, '40', 40],
    [99.5, '100', 100],
    [100, '100', 100],
    [180, '180', 180],
    [181, '181', 181],
    [260, '260', 260],
    [261, '261', 261],
    [400, '400', 400],
  ])('formats mg/dL %s as %s', (mgdl, text, display) => {
    expect(readGlucose(mgdl, 'mg/dL', 'en')).toEqual({ kind: 'value', mgdl, display, text });
  });

  test.each([
    [40, '2.2', 2.2],
    [99.5, '5.5', 5.5],
    [100, '5.6', 5.6],
    [180, '10.0', 10.0],
    [181, '10.0', 10.0],
    [260, '14.4', 14.4],
    [261, '14.5', 14.5],
    [400, '22.2', 22.2],
  ])('formats mmol/L %s as %s in en', (mgdl, text, display) => {
    expect(readGlucose(mgdl, 'mmol/L', 'en')).toEqual({ kind: 'value', mgdl, display, text });
  });

  test('formats mmol/L with decimal comma in pl', () => {
    expect(readGlucose(100, 'mmol/L', 'pl')).toEqual({
      kind: 'value',
      mgdl: 100,
      display: 5.6,
      text: '5,6',
    });
    expect(readGlucose(180, 'mmol/L', 'pl')).toEqual({
      kind: 'value',
      mgdl: 180,
      display: 10.0,
      text: '10,0',
    });
  });

  test('classifies below sensor range as 39 <= mgdl < 40', () => {
    expect(readGlucose(39, 'mg/dL', 'en')).toEqual({ kind: 'below-range' });
    expect(readGlucose(39.5, 'mg/dL', 'en')).toEqual({ kind: 'below-range' });
    expect(readGlucose(39.5, 'mmol/L', 'en')).toEqual({ kind: 'below-range' });
    expect(readGlucose(40, 'mg/dL', 'en')).toEqual({
      kind: 'value',
      mgdl: 40,
      display: 40,
      text: '40',
    });
  });

  test('classifies above sensor range as > 400', () => {
    expect(readGlucose(401, 'mg/dL', 'en')).toEqual({ kind: 'above-range' });
    expect(readGlucose(401, 'mmol/L', 'en')).toEqual({ kind: 'above-range' });
  });

  test.each([1, 9, 12])('classifies 0 < mgdl < 39 (%s) as sensor-error', (code) => {
    expect(readGlucose(code, 'mg/dL', 'en')).toEqual({ kind: 'sensor-error', code });
  });

  test.each([
    null,
    undefined,
    Number.NaN,
    Number.POSITIVE_INFINITY,
    Number.NEGATIVE_INFINITY,
    0,
    -5,
  ])('classifies invalid input %s as none without throwing', (value) => {
    expect(readGlucose(value, 'mg/dL', 'en')).toEqual({ kind: 'none' });
  });
});

describe('readMeterGlucose', () => {
  test.each([
    [1, '1', 1],
    [12, '12', 12],
    [30, '30', 30],
    [39, '39', 39],
    [120, '120', 120],
    [401, '401', 401],
    [450, '450', 450],
  ])(
    'returns measured mg/dL value %s without CGM error codes or range caps',
    (mgdl, text, display) => {
      expect(readMeterGlucose(mgdl, 'mg/dL', 'en')).toEqual({ kind: 'value', mgdl, display, text });
    },
  );

  test('formats meter values in mmol/L using locale decimal separator', () => {
    expect(readMeterGlucose(30, 'mmol/L', 'en')).toEqual({
      kind: 'value',
      mgdl: 30,
      display: 1.7,
      text: '1.7',
    });
    expect(readMeterGlucose(30, 'mmol/L', 'pl')).toEqual({
      kind: 'value',
      mgdl: 30,
      display: 1.7,
      text: '1,7',
    });
    expect(readMeterGlucose(450, 'mmol/L', 'en')).toEqual({
      kind: 'value',
      mgdl: 450,
      display: 25,
      text: '25.0',
    });
  });

  test('classifies out-of-range meter values as urgent-low and urgent-high', () => {
    expect(classifyGlucose(30, 'mg/dL', DEFAULT_THRESHOLDS)).toBe('urgent-low');
    expect(classifyGlucose(450, 'mg/dL', DEFAULT_THRESHOLDS)).toBe('urgent-high');
  });

  test.each([
    null,
    undefined,
    Number.NaN,
    Number.POSITIVE_INFINITY,
    Number.NEGATIVE_INFINITY,
    0,
    -5,
  ])('returns none for invalid meter input %s without throwing', (value) => {
    expect(readMeterGlucose(value, 'mg/dL', 'en')).toEqual({ kind: 'none' });
  });
});

describe('classifyGlucose', () => {
  test.each([
    [54, 'urgent-low'],
    [55, 'low'],
    [79, 'low'],
    [80, 'in-range'],
    [180, 'in-range'],
    [181, 'high'],
    [260, 'high'],
    [261, 'urgent-high'],
  ])('mg/dL threshold check: %s → %s', (mgdl, expected) => {
    expect(classifyGlucose(mgdl, 'mg/dL')).toBe(expected);
  });

  test.each([
    [54, 'urgent-low'], // 54 → 3.0, bgLow 55 → 3.1 so 3.0 < 3.1 → urgent-low
    [55, 'low'],
    [79, 'in-range'], // 79 → 4.4, bgTargetBottom 80 → 4.4
    [80, 'in-range'],
    [180, 'in-range'],
    [181, 'in-range'], // both 180 and 181 round to 10.0 mmol/L
    [260, 'high'],
    [261, 'urgent-high'], // 260 → 14.4, 261 → 14.5
  ])('mmol/L threshold check (rounded both sides): %s → %s', (mgdl, expected) => {
    expect(classifyGlucose(mgdl, 'mmol/L')).toBe(expected);
  });

  test('equal to threshold stays in the less severe band', () => {
    expect(classifyGlucose(55, 'mg/dL', DEFAULT_THRESHOLDS)).toBe('low');
    expect(classifyGlucose(80, 'mg/dL', DEFAULT_THRESHOLDS)).toBe('in-range');
    expect(classifyGlucose(180, 'mg/dL', DEFAULT_THRESHOLDS)).toBe('in-range');
    expect(classifyGlucose(260, 'mg/dL', DEFAULT_THRESHOLDS)).toBe('high');
  });

  test('181 vs 180 mmol collision classifies as in-range in mmol/L and high in mg/dL', () => {
    expect(classifyGlucose(181, 'mg/dL', DEFAULT_THRESHOLDS)).toBe('high');
    expect(classifyGlucose(181, 'mmol/L', DEFAULT_THRESHOLDS)).toBe('in-range');
  });
});

describe('formatDelta', () => {
  test('formats positive, negative and zero deltas in mg/dL using Math.round(a - b)', () => {
    expect(formatDelta(112, 100, 'mg/dL', 'en')).toEqual({ kind: 'value', value: 12, text: '+12' });
    expect(formatDelta(95, 100, 'mg/dL', 'en')).toEqual({ kind: 'value', value: -5, text: '-5' });
    expect(formatDelta(100, 100, 'mg/dL', 'en')).toEqual({ kind: 'value', value: 0, text: '+0' });
    // Math.round(100.4 - 99.6) = Math.round(0.8) = 1, whereas round(100.4) - round(99.6) = 100 - 100 = 0
    expect(formatDelta(100.4, 99.6, 'mg/dL', 'en')).toEqual({
      kind: 'value',
      value: 1,
      text: '+1',
    });
  });

  test('formats mmol/L delta as difference of shown values', () => {
    // 100 → 5.6, 109 → 6.1, diff = +0.5
    expect(formatDelta(109, 100, 'mmol/L', 'en')).toEqual({
      kind: 'value',
      value: 0.5,
      text: '+0.5',
    });
    expect(formatDelta(100, 109, 'mmol/L', 'en')).toEqual({
      kind: 'value',
      value: -0.5,
      text: '-0.5',
    });
    // 181 → 10.0, 180 → 10.0, diff = +0.0
    expect(formatDelta(181, 180, 'mmol/L', 'en')).toEqual({
      kind: 'value',
      value: 0,
      text: '+0.0',
    });
    expect(formatDelta(109, 100, 'mmol/L', 'pl')).toEqual({
      kind: 'value',
      value: 0.5,
      text: '+0,5',
    });
  });

  test.each([
    [39, 100],
    [100, 39],
    [39.5, 100],
    [401, 100],
    [100, 401],
    [12, 100],
    [100, 12],
    [null, 100],
    [100, null],
    [undefined, 100],
    [Number.NaN, 100],
  ])('returns none when either reading (%s, %s) is not a plain value', (current, previous) => {
    expect(formatDelta(current, previous, 'mg/dL', 'en')).toEqual({ kind: 'none' });
    expect(formatDelta(current, previous, 'mmol/L', 'en')).toEqual({ kind: 'none' });
  });
});
