// The text alternative's numbers for the visible window. Pure; unit-tested in summary.test.ts.
import {
  classifyGlucose,
  readGlucose,
  type GlucoseRange,
  type GlucoseUnit,
  type Thresholds,
} from '../../glucose/format';
import type { ChartReading } from './model';

export interface SummaryReading {
  at: number;
  /** As stored, so `GlucoseValue` shows below/above sensor range as words, never as 40/400. */
  mgdl: number;
}

export interface WindowSummary {
  /** Readings with a value or below/above sensor range. Sensor errors and missing samples excluded. */
  readingCount: number;
  /** Sensor errors and missing samples. */
  sensorErrorCount: number;
  last: SummaryReading | null;
  lowest: SummaryReading | null;
  highest: SummaryReading | null;
  /** Readings per range (below/above sensor range count as urgent low/high), same total as `readingCount`. */
  rangeCounts: Record<GlucoseRange, number>;
}

/** Below sensor range sorts lowest, above sensor range highest. */
function rank(mgdl: number): number {
  if (mgdl < 40) {
    return Number.NEGATIVE_INFINITY;
  }
  if (mgdl > 400) {
    return Number.POSITIVE_INFINITY;
  }
  return mgdl;
}

/**
 * Summary of `readings` (sorted ascending, already limited to the visible window). Ties keep the earliest
 * reading for lowest and highest.
 */
export function summarize(
  readings: readonly ChartReading[],
  unit: GlucoseUnit,
  thresholds: Thresholds,
): WindowSummary {
  const rangeCounts: Record<GlucoseRange, number> = {
    'urgent-low': 0,
    low: 0,
    'in-range': 0,
    high: 0,
    'urgent-high': 0,
  };
  let readingCount = 0;
  let sensorErrorCount = 0;
  let last: SummaryReading | null = null;
  let lowest: SummaryReading | null = null;
  let highest: SummaryReading | null = null;

  for (const reading of readings) {
    const parsed = readGlucose(reading.mgdl, unit);
    if (parsed.kind === 'none' || parsed.kind === 'sensor-error' || reading.mgdl === null) {
      sensorErrorCount += 1;
      continue;
    }
    const range: GlucoseRange =
      parsed.kind === 'below-range'
        ? 'urgent-low'
        : parsed.kind === 'above-range'
          ? 'urgent-high'
          : classifyGlucose(parsed.mgdl, unit, thresholds);
    rangeCounts[range] += 1;
    readingCount += 1;
    const current = { at: reading.at, mgdl: reading.mgdl };
    last = current;
    if (lowest === null || rank(current.mgdl) < rank(lowest.mgdl)) {
      lowest = current;
    }
    if (highest === null || rank(current.mgdl) > rank(highest.mgdl)) {
      highest = current;
    }
  }

  return { readingCount, sensorErrorCount, last, lowest, highest, rangeCounts };
}

/** Whether the window shows a different calendar day (local time) at its start and end. */
export function spansDays(start: number, end: number): boolean {
  const first = new Date(start);
  const lastInstant = new Date(Math.max(start, end - 1));
  return first.toDateString() !== lastInstant.toDateString();
}
