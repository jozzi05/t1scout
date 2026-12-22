import type { ChartReading, ChartTreatment } from './layout';

const MINUTE_MS = 60_000;
const HOUR_MS = 60 * MINUTE_MS;

export const BASE_START = Date.parse('2026-12-21T08:00:00.000Z');
export const BASE_END_3H = BASE_START + 3 * HOUR_MS;
export const BASE_END_2H = BASE_START + 2 * HOUR_MS;
export const BASE_END_6H = BASE_START + 6 * HOUR_MS;
export const BASE_END_12H = BASE_START + 12 * HOUR_MS;
export const BASE_END_24H = BASE_START + 24 * HOUR_MS;

const WAVE_5M: readonly number[] = [
  112, 118, 126, 138, 152, 168, 184, 198, 210, 224, 240, 265, 250, 228, 205, 182, 160, 142, 128,
  115, 102, 90, 78, 72, 65, 58, 52, 48, 56, 68, 82, 96, 108, 116, 122, 118,
];

function directionFor(delta: number): string {
  if (delta >= 12) return 'DoubleUp';
  if (delta >= 6) return 'SingleUp';
  if (delta >= 3) return 'FortyFiveUp';
  if (delta <= -12) return 'DoubleDown';
  if (delta <= -6) return 'SingleDown';
  if (delta <= -3) return 'FortyFiveDown';
  return 'Flat';
}

/** Generates deterministic SGV readings across `[start, end)`. */
export function generateSgvSeries(
  start: number,
  end: number,
  stepMinutes = 5,
  prefix = 's',
): ChartReading[] {
  const stepMs = stepMinutes * MINUTE_MS;
  const result: ChartReading[] = [];
  let index = 0;
  for (let at = start; at < end; at += stepMs) {
    const mgdl = WAVE_5M[index % WAVE_5M.length] ?? 110;
    const prev = index > 0 ? (WAVE_5M[(index - 1) % WAVE_5M.length] ?? 110) : mgdl;
    result.push({
      id: `${prefix}-${String(index)}`,
      at,
      mgdl,
      type: 'sgv',
      direction: directionFor(mgdl - prev),
    });
    index += 1;
  }
  return result;
}

export const DEFAULT_3H_READINGS: readonly ChartReading[] = generateSgvSeries(
  BASE_START,
  BASE_END_3H,
  5,
);

export const RANGE_2H_READINGS: readonly ChartReading[] = generateSgvSeries(
  BASE_START,
  BASE_END_2H,
  5,
  'r2',
);

export const RANGE_6H_READINGS: readonly ChartReading[] = generateSgvSeries(
  BASE_START,
  BASE_END_6H,
  5,
  'r6',
);

export const RANGE_12H_READINGS: readonly ChartReading[] = generateSgvSeries(
  BASE_START,
  BASE_END_12H,
  5,
  'r12',
);

/** 24 hours of 1-minute data: exactly 1,440 readings. */
export const RANGE_24H_READINGS: readonly ChartReading[] = generateSgvSeries(
  BASE_START,
  BASE_END_24H,
  1,
  'r24',
);

export const SAMPLE_TREATMENTS: readonly ChartTreatment[] = [
  { id: 't-carbs', at: BASE_START + 30 * MINUTE_MS, carbs: 45 },
  { id: 't-insulin', at: BASE_START + 60 * MINUTE_MS, insulin: 3.5 },
  { id: 't-note', at: BASE_START + 90 * MINUTE_MS, notes: 'Walked after breakfast' },
];

export const MEAL_BOLUS_TREATMENTS: readonly ChartTreatment[] = [
  {
    id: 't-meal',
    at: BASE_START + 45 * MINUTE_MS,
    carbs: 60,
    insulin: 4.5,
    notes: 'Pasta lunch',
  },
];

export const LONG_NOTE_TREATMENTS: readonly ChartTreatment[] = [
  {
    id: 't-long',
    at: BASE_START + 45 * MINUTE_MS,
    carbs: 35,
    notes:
      'Longer note describing a meal, an outdoor walk, and a minor infusion set adjustment that should wrap neatly inside the table cell without causing horizontal page overflow on narrow screens.',
  },
];

export const WITH_MBG_READINGS: readonly ChartReading[] = [
  ...DEFAULT_3H_READINGS.slice(0, 20),
  { id: 'mbg-1', at: BASE_START + 100 * MINUTE_MS, mgdl: 124, type: 'mbg' },
  { id: 'mbg-2', at: BASE_START + 150 * MINUTE_MS, mgdl: 138, type: 'mbg' },
];

export const GAPS_READINGS: readonly ChartReading[] = [
  ...DEFAULT_3H_READINGS.slice(0, 10),
  ...DEFAULT_3H_READINGS.slice(22),
];

export const SENSOR_ERRORS_READINGS: readonly ChartReading[] = [
  ...DEFAULT_3H_READINGS.slice(0, 8),
  { id: 'err-1', at: BASE_START + 40 * MINUTE_MS, mgdl: 12, type: 'sgv' },
  { id: 'err-2', at: BASE_START + 45 * MINUTE_MS, mgdl: null, type: 'sgv' },
  ...DEFAULT_3H_READINGS.slice(12, 24),
];

export const BELOW_ABOVE_READINGS: readonly ChartReading[] = [
  { id: 'ba-1', at: BASE_START + 15 * MINUTE_MS, mgdl: 39, type: 'sgv', direction: 'DoubleDown' },
  { id: 'ba-2', at: BASE_START + 45 * MINUTE_MS, mgdl: 112, type: 'sgv', direction: 'Flat' },
  { id: 'ba-3', at: BASE_START + 75 * MINUTE_MS, mgdl: 401, type: 'sgv', direction: 'DoubleUp' },
];

export const SINGLE_READING: readonly ChartReading[] = [
  { id: 'single-1', at: BASE_START + 60 * MINUTE_MS, mgdl: 118, type: 'sgv', direction: 'Flat' },
];
