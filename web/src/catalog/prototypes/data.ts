// Made-up data for the design prototypes (docs/design/README.md). Everything is derived from the synthetic
// wave of the chart fixtures or typed in here: no real readings, treatments, names or devices.
import {
  DAY_READINGS,
  DAY_START,
  FIXTURE_END,
  TWO_WEEKS_READINGS,
  TWO_WEEKS_START,
} from '../../components/GlucoseChart/fixtures';
import { DAY_MS, HOUR_MS, MINUTE_MS, type ChartReading } from '../../components/GlucoseChart/model';
import { summarize } from '../../components/GlucoseChart/summary';
import { readGlucose, type GlucoseRange, type Thresholds } from '../../glucose/format';

/**
 * The ranges of the international consensus on time in range (Battelino et al. 2019): below 54, 54–69,
 * 70–180, 181–250 and above 250 mg/dL. The report uses them for the chart, the table and every value, so its
 * shares can stand next to the consensus targets.
 */
export const CONSENSUS_THRESHOLDS: Thresholds = {
  bgLow: 54,
  bgTargetBottom: 70,
  bgTargetTop: 180,
  bgHigh: 250,
};

/** Consensus targets for most adults, as shares of readings. Low and high include the urgent ranges. */
export const CONSENSUS_TARGETS: Record<GlucoseRange, { kind: 'under' | 'atLeast'; share: number }> =
  {
    'urgent-low': { kind: 'under', share: 0.01 },
    low: { kind: 'under', share: 0.04 },
    'in-range': { kind: 'atLeast', share: 0.7 },
    high: { kind: 'under', share: 0.25 },
    'urgent-high': { kind: 'under', share: 0.05 },
  };

export type TreatmentKind = 'mealBolus' | 'correctionBolus' | 'carbs' | 'siteChange' | 'note';

export interface TreatmentRow {
  id: string;
  at: number;
  kind: TreatmentKind;
  carbs?: number;
  insulin?: number;
  /** Key of a made-up note in the translations. */
  note?: 'breakfast' | 'walk' | 'newSite';
}

/**
 * Made-up treatments of the fixture day, newest first. The Glucose chart and the Treatments screen both show
 * these rows, so times, amounts and notes agree between the screens.
 */
export const TREATMENT_LOG: readonly TreatmentRow[] = [
  { id: 't-snack', at: FIXTURE_END - 40 * MINUTE_MS, kind: 'carbs', carbs: 15 },
  { id: 't-correction', at: FIXTURE_END - 90 * MINUTE_MS, kind: 'correctionBolus', insulin: 1.5 },
  { id: 't-meal', at: FIXTURE_END - 150 * MINUTE_MS, kind: 'mealBolus', carbs: 45, insulin: 4.5 },
  { id: 't-walk', at: FIXTURE_END - 5 * HOUR_MS, kind: 'note', note: 'walk' },
  {
    id: 't-breakfast',
    at: FIXTURE_END - 7 * HOUR_MS,
    kind: 'mealBolus',
    carbs: 60,
    insulin: 6,
    note: 'breakfast',
  },
  { id: 't-site', at: FIXTURE_END - 8 * HOUR_MS, kind: 'siteChange', note: 'newSite' },
];

/** Sensor interval of the fixtures. */
const STEP_MS = 5 * MINUTE_MS;

export type GlucoseScenarioId = 'default' | 'urgent-low' | 'stale' | 'no-data';

/** What the Glucose screen gets: the chart's data and clock; the header shows the last reading of it. */
export interface GlucoseScenario {
  readings: readonly ChartReading[];
  /** The rows of the treatment log up to the clock (the Treatments screen shows the same log). */
  treatments: readonly TreatmentRow[];
  /** Loaded range `[start, end)`. */
  start: number;
  end: number;
  /** The fixed clock. */
  now: number;
  isStale: boolean;
}

/** The fixture day cut at `lastAt` (inclusive), with the clock `age` after it. */
function cutAt(lastAt: number, age: number): GlucoseScenario {
  const now = lastAt + age;
  return {
    readings: DAY_READINGS.filter((reading) => reading.at <= lastAt),
    treatments: TREATMENT_LOG.filter((treatment) => treatment.at <= now),
    start: now - DAY_MS,
    end: now,
    now,
    isStale: false,
  };
}

/** The newest reading of the fixture day: 118 mg/dL, in range. */
const LAST_AT = FIXTURE_END - STEP_MS;
/** The lowest point of the fixture wave: 48 mg/dL, 45 minutes before the end. */
const LOWEST_AT = FIXTURE_END - 45 * MINUTE_MS;

export const GLUCOSE_SCENARIOS: Record<GlucoseScenarioId, GlucoseScenario> = {
  default: cutAt(LAST_AT, 2 * MINUTE_MS),
  'urgent-low': cutAt(LOWEST_AT, 2 * MINUTE_MS),
  // The sensor stopped 25 minutes ago: the last reading is still shown, marked stale.
  stale: { ...cutAt(LAST_AT - 20 * MINUTE_MS, 25 * MINUTE_MS), isStale: true },
  'no-data': {
    readings: [],
    treatments: [],
    start: DAY_START,
    end: FIXTURE_END,
    now: FIXTURE_END,
    isStale: false,
  },
};

/** The newest reading and the one before it (for the delta); `null` where there is none. */
export function latestReadings(readings: readonly ChartReading[]): {
  current: ChartReading | null;
  previous: ChartReading | null;
} {
  return { current: readings.at(-1) ?? null, previous: readings.at(-2) ?? null };
}

/** Carbs (g) and insulin (U) totals of treatments. */
export function treatmentTotals(treatments: readonly { carbs?: number; insulin?: number }[]): {
  carbs: number;
  insulin: number;
} {
  return treatments.reduce<{ carbs: number; insulin: number }>(
    (totals, treatment) => ({
      carbs: totals.carbs + (treatment.carbs ?? 0),
      insulin: totals.insulin + (treatment.insulin ?? 0),
    }),
    { carbs: 0, insulin: 0 },
  );
}

export interface GlucoseStatistics {
  /** Mean of the plain readings, mg/dL; `null` without readings. */
  meanMgdl: number | null;
  /** Coefficient of variation (standard deviation / mean), 0–1. */
  variation: number | null;
  /** Glucose management indicator, % (Bergenstal et al. 2018: 3.31 + 0.02392 × mean mg/dL). */
  gmi: number | null;
  /** Readings received / readings expected in `span` at one per five minutes, 0–1. */
  coverage: number;
}

/**
 * Report statistics of sensor readings over `span` ms. Missing samples and sensor errors are left out; readings
 * below or above the sensor range count for coverage and enter the mean as 40 and 400 mg/dL (the AGP convention),
 * as the time-in-range table counts them as urgent low and urgent high.
 */
export function glucoseStatistics(
  readings: readonly ChartReading[],
  span: number,
): GlucoseStatistics {
  const values = readings.flatMap((reading) => {
    const glucose = readGlucose(reading.mgdl, 'mg/dL');
    if (glucose.kind === 'value') return [glucose.mgdl];
    if (glucose.kind === 'below-range') return [40];
    if (glucose.kind === 'above-range') return [400];
    return [];
  });
  const coverage = span > 0 ? Math.min(1, values.length / (span / STEP_MS)) : 0;
  if (values.length === 0) {
    return { meanMgdl: null, variation: null, gmi: null, coverage };
  }
  const mean = values.reduce((sum, value) => sum + value, 0) / values.length;
  const variance = values.reduce((sum, value) => sum + (value - mean) ** 2, 0) / values.length;
  return {
    meanMgdl: mean,
    variation: Math.sqrt(variance) / mean,
    gmi: 3.31 + 0.02392 * mean,
    coverage,
  };
}

/** Share of readings in each range, 0–1 (all 0 without readings). The chart summary uses the same counts. */
export function rangeShares(
  readings: readonly ChartReading[],
  thresholds: Thresholds,
): Record<GlucoseRange, number> {
  const { rangeCounts, readingCount } = summarize(readings, 'mg/dL', thresholds);
  const share = (range: GlucoseRange) => (readingCount > 0 ? rangeCounts[range] / readingCount : 0);
  return {
    'urgent-low': share('urgent-low'),
    low: share('low'),
    'in-range': share('in-range'),
    high: share('high'),
    'urgent-high': share('urgent-high'),
  };
}

/** Per-day shift of the fixture wave (mg/dL), so the 14 report days differ from each other. */
const DAY_SHIFTS = [-6, 4, 12, -4, 0, 18, -8, 6, -6, 10, 2, -8, 14, -2];

export const REPORT_START = TWO_WEEKS_START;
export const REPORT_END = FIXTURE_END;
export const REPORT_SPAN = REPORT_END - REPORT_START;

/** 14 days of readings for the report: the fixture wave, shifted a little each day. */
export const REPORT_READINGS: readonly ChartReading[] = TWO_WEEKS_READINGS.map((reading) => ({
  ...reading,
  mgdl:
    reading.mgdl === null
      ? null
      : reading.mgdl + (DAY_SHIFTS[Math.floor((reading.at - REPORT_START) / DAY_MS)] ?? 0),
}));

export interface ReportDay {
  id: string;
  /** Local midnight that starts the day, epoch ms. */
  date: number;
  meanMgdl: number | null;
  inRange: number;
  /** Readings below the target range (low and urgent low). */
  lowReadings: number;
  carbs: number;
  insulin: number;
}

/** Made-up daily carbs (g) and insulin (U) of the last seven report days. */
const DAY_TREATMENTS = [
  { carbs: 182, insulin: 31.5 },
  { carbs: 164, insulin: 28 },
  { carbs: 205, insulin: 35.5 },
  { carbs: 148, insulin: 26.5 },
  { carbs: 176, insulin: 30 },
  { carbs: 221, insulin: 38 },
  { carbs: 159, insulin: 27.5 },
];

/** Local midnight `daysBack` calendar days before the day of `at` (Date handles daylight saving). */
function localMidnight(at: number, daysBack: number): number {
  const day = new Date(at);
  return new Date(day.getFullYear(), day.getMonth(), day.getDate() - daysBack).getTime();
}

/** The last seven complete calendar days (in the reader's time zone) of the report, newest first. */
export const REPORT_DAYS: readonly ReportDay[] = DAY_TREATMENTS.map((totals, index) => {
  const date = localMidnight(REPORT_END, index + 1);
  const next = localMidnight(REPORT_END, index);
  const readings = REPORT_READINGS.filter((reading) => reading.at >= date && reading.at < next);
  const { rangeCounts } = summarize(readings, 'mg/dL', CONSENSUS_THRESHOLDS);
  return {
    id: `day-${String(index)}`,
    date,
    meanMgdl: glucoseStatistics(readings, next - date).meanMgdl,
    inRange: rangeShares(readings, CONSENSUS_THRESHOLDS)['in-range'],
    lowReadings: rangeCounts.low + rangeCounts['urgent-low'],
    ...totals,
  };
});
