import { describe, expect, test } from 'vitest';

import type { ChartReading } from './layout';
import { buildSummary } from './summary';

const MIN = 60_000;
const START = Date.parse('2026-12-21T08:00:00.000Z');
const END = START + 3 * 60 * MIN;

describe('GlucoseChart summary', () => {
  test('counts valid SGV only, separates sensor errors and nulls, and uses SGV for lastAt', () => {
    const readings: ChartReading[] = [
      { id: 'r1', at: START + 10 * MIN, mgdl: 120, type: 'sgv' },
      { id: 'err', at: START + 15 * MIN, mgdl: 12, type: 'sgv' },
      { id: 'nil', at: START + 20 * MIN, mgdl: null, type: 'sgv' },
      { id: 'r2', at: START + 30 * MIN, mgdl: 185, type: 'sgv' },
      { id: 'r3', at: START + 45 * MIN, mgdl: 95, type: 'sgv' },
    ];

    const summary = buildSummary(readings, START, END, 'mg/dL', 'en');

    expect(summary.readingCount).toBe(3);
    expect(summary.sensorErrorCount).toBe(2);
    expect(summary.meterCount).toBe(0);
    expect(summary.hasSensorReadings).toBe(true);
    expect(summary.first).toEqual({ kind: 'value', mgdl: 120 });
    expect(summary.last).toEqual({ kind: 'value', mgdl: 95 });
    expect(summary.lastAt).toBe(START + 45 * MIN);
    expect(summary.lowest).toEqual({ kind: 'value', mgdl: 95 });
    expect(summary.highest).toEqual({ kind: 'value', mgdl: 185 });
  });

  test('reports below-range and above-range as kinds, not 40 or 400', () => {
    const readings: ChartReading[] = [
      { id: 'r1', at: START + 10 * MIN, mgdl: 39, type: 'sgv' },
      { id: 'r2', at: START + 20 * MIN, mgdl: 112, type: 'sgv' },
      { id: 'r3', at: START + 30 * MIN, mgdl: 401, type: 'sgv' },
    ];

    const summary = buildSummary(readings, START, END, 'mmol/L', 'en');

    expect(summary.first).toEqual({ kind: 'below-range' });
    expect(summary.last).toEqual({ kind: 'above-range' });
    expect(summary.lowest).toEqual({ kind: 'below-range' });
    expect(summary.highest).toEqual({ kind: 'above-range' });
  });

  test('counts MBG separately and never lets a later MBG become last', () => {
    const readings: ChartReading[] = [
      { id: 'sgv1', at: START + 10 * MIN, mgdl: 115, type: 'sgv' },
      { id: 'mbg1', at: START + 50 * MIN, mgdl: 240, type: 'mbg' },
    ];

    const summary = buildSummary(readings, START, END, 'mg/dL', 'en');

    expect(summary.readingCount).toBe(1);
    expect(summary.meterCount).toBe(1);
    expect(summary.last).toEqual({ kind: 'value', mgdl: 115 });
    expect(summary.lastAt).toBe(START + 10 * MIN);
    expect(summary.highest).toEqual({ kind: 'value', mgdl: 115 });
  });

  test('MBG without SGV reports no sensor readings while keeping meter count', () => {
    const readings: ChartReading[] = [{ id: 'mbg1', at: START + 20 * MIN, mgdl: 130, type: 'mbg' }];

    const summary = buildSummary(readings, START, END, 'mg/dL', 'en');

    expect(summary.hasSensorReadings).toBe(false);
    expect(summary.readingCount).toBe(0);
    expect(summary.meterCount).toBe(1);
    expect(summary.lastAt).toBeNull();
  });

  test('errors-only and nulls-only yield readingCount 0 and sensorErrorCount', () => {
    const readings: ChartReading[] = [
      { id: 'err', at: START + 10 * MIN, mgdl: 3, type: 'sgv' },
      { id: 'nil', at: START + 20 * MIN, mgdl: null, type: 'sgv' },
    ];

    const summary = buildSummary(readings, START, END, 'mg/dL', 'en');

    expect(summary.hasSensorReadings).toBe(false);
    expect(summary.readingCount).toBe(0);
    expect(summary.sensorErrorCount).toBe(2);
  });
});
