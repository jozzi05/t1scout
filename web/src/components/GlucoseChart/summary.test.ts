import { describe, expect, test } from 'vitest';

import { DEFAULT_THRESHOLDS } from '../../glucose/format';
import type { ChartReading } from './model';
import { spansDays, summarize } from './summary';

function reading(at: number, mgdl: number | null): ChartReading {
  return { id: String(at), at, mgdl };
}

describe('summarize', () => {
  test('counts readings per range and sensor errors apart', () => {
    const summary = summarize(
      [
        reading(1, 50),
        reading(2, 70),
        reading(3, 120),
        reading(4, 12),
        reading(5, null),
        reading(6, 300),
      ],
      'mg/dL',
      DEFAULT_THRESHOLDS,
    );
    expect(summary.readingCount).toBe(4);
    expect(summary.sensorErrorCount).toBe(2);
    expect(summary.rangeCounts).toEqual({
      'urgent-low': 1,
      low: 1,
      'in-range': 1,
      high: 0,
      'urgent-high': 1,
    });
    expect(summary.last).toEqual({ at: 6, mgdl: 300 });
  });

  test('below and above sensor range rank lowest and highest, as stored', () => {
    const summary = summarize(
      [reading(1, 45), reading(2, 39), reading(3, 401), reading(4, 390)],
      'mg/dL',
      DEFAULT_THRESHOLDS,
    );
    expect(summary.lowest).toEqual({ at: 2, mgdl: 39 });
    expect(summary.highest).toEqual({ at: 3, mgdl: 401 });
    expect(summary.rangeCounts['urgent-low']).toBe(2);
    expect(summary.rangeCounts['urgent-high']).toBe(2);
  });

  test('ties keep the earliest reading', () => {
    const summary = summarize([reading(1, 100), reading(2, 100)], 'mg/dL', DEFAULT_THRESHOLDS);
    expect(summary.lowest?.at).toBe(1);
    expect(summary.highest?.at).toBe(1);
  });

  test('no readings gives empty values', () => {
    expect(summarize([], 'mmol/L', DEFAULT_THRESHOLDS)).toEqual({
      readingCount: 0,
      sensorErrorCount: 0,
      last: null,
      lowest: null,
      highest: null,
      rangeCounts: { 'urgent-low': 0, low: 0, 'in-range': 0, high: 0, 'urgent-high': 0 },
    });
  });
});

describe('spansDays', () => {
  test('compares local calendar days of the first and last instant', () => {
    const midnight = new Date(2026, 11, 21).getTime();
    expect(spansDays(midnight, midnight + 24 * 3_600_000)).toBe(false);
    expect(spansDays(midnight - 3_600_000, midnight + 3_600_000)).toBe(true);
  });
});
