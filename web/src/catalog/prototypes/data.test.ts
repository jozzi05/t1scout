import { describe, expect, test } from 'vitest';

import { DAY_MS, MINUTE_MS, type ChartReading } from '../../components/GlucoseChart/model';
import {
  CONSENSUS_THRESHOLDS,
  GLUCOSE_SCENARIOS,
  glucoseStatistics,
  latestReadings,
  rangeShares,
  REPORT_DAYS,
  REPORT_READINGS,
  TREATMENT_LOG,
  treatmentTotals,
} from './data';

function readings(values: (number | null)[]): ChartReading[] {
  return values.map((mgdl, index) => ({
    id: `r-${String(index)}`,
    at: index * 5 * MINUTE_MS,
    mgdl,
  }));
}

describe('glucoseStatistics', () => {
  test('mean, variation, GMI and coverage of plain readings', () => {
    const stats = glucoseStatistics(readings([100, 200]), 20 * MINUTE_MS);
    expect(stats.meanMgdl).toBe(150);
    expect(stats.variation).toBeCloseTo(50 / 150, 10);
    expect(stats.gmi).toBeCloseTo(3.31 + 0.02392 * 150, 10);
    expect(stats.coverage).toBe(0.5);
  });

  test('leaves out missing samples and sensor errors', () => {
    const stats = glucoseStatistics(readings([120, null, 12]), 15 * MINUTE_MS);
    expect(stats.meanMgdl).toBe(120);
    expect(stats.variation).toBe(0);
    expect(stats.coverage).toBeCloseTo(1 / 3, 10);
  });

  test('counts readings below and above the sensor range as 40 and 400 mg/dL', () => {
    const stats = glucoseStatistics(readings([120, 39, 401]), 25 * MINUTE_MS);
    expect(stats.meanMgdl).toBeCloseTo((120 + 40 + 400) / 3, 10);
    expect(stats.coverage).toBeCloseTo(0.6, 10);
  });

  test('no readings give no figures', () => {
    expect(glucoseStatistics([], DAY_MS)).toEqual({
      meanMgdl: null,
      variation: null,
      gmi: null,
      coverage: 0,
    });
  });
});

describe('rangeShares', () => {
  test('shares follow the consensus limits and add up to one', () => {
    expect(
      rangeShares(readings([50, 60, 70, 180, 181, 250, 251, 120]), CONSENSUS_THRESHOLDS),
    ).toEqual({
      'urgent-low': 0.125,
      low: 0.125,
      'in-range': 0.375,
      high: 0.25,
      'urgent-high': 0.125,
    });
  });

  test('no readings give zero shares', () => {
    expect(rangeShares([], CONSENSUS_THRESHOLDS)['in-range']).toBe(0);
  });
});

describe('treatmentTotals', () => {
  test('adds carbs and insulin, treating missing amounts as zero', () => {
    expect(
      treatmentTotals([{ carbs: 45, insulin: 4.5 }, { insulin: 1.5 }, { carbs: 15 }, {}]),
    ).toEqual({
      carbs: 60,
      insulin: 6,
    });
  });
});

describe('prototype data', () => {
  test('the urgent-low scenario ends on an urgent low and shows nothing after its clock', () => {
    const scenario = GLUCOSE_SCENARIOS['urgent-low'];
    const { current, previous } = latestReadings(scenario.readings);
    expect(current?.mgdl).toBe(48);
    expect(previous?.mgdl).toBe(52);
    expect(scenario.end).toBe(scenario.now);
    expect(scenario.readings.every((reading) => reading.at < scenario.end)).toBe(true);
    expect(scenario.treatments.every((treatment) => treatment.at <= scenario.now)).toBe(true);
    expect(scenario.treatments.map((treatment) => treatment.id)).not.toContain('t-snack');
  });

  test('the Glucose chart gets the same treatment rows as the Treatments screen', () => {
    expect(GLUCOSE_SCENARIOS.default.treatments).toEqual(TREATMENT_LOG);
  });

  test('the stale scenario has a last reading 25 minutes old', () => {
    const scenario = GLUCOSE_SCENARIOS.stale;
    const { current } = latestReadings(scenario.readings);
    expect(scenario.isStale).toBe(true);
    expect(scenario.now - (current?.at ?? 0)).toBe(25 * MINUTE_MS);
  });

  test('the no-data scenario has no latest reading', () => {
    expect(latestReadings(GLUCOSE_SCENARIOS['no-data'].readings)).toEqual({
      current: null,
      previous: null,
    });
  });

  test('report readings stay plain sensor values and the days differ', () => {
    expect(
      REPORT_READINGS.every(
        (reading) => reading.mgdl !== null && reading.mgdl >= 40 && reading.mgdl <= 400,
      ),
    ).toBe(true);
    expect(REPORT_DAYS).toHaveLength(7);
    expect(REPORT_DAYS.every((day) => new Date(day.date).getHours() === 0)).toBe(true);
    expect(new Set(REPORT_DAYS.map((day) => day.meanMgdl)).size).toBeGreaterThan(1);
  });
});
