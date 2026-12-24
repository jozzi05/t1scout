// Generated readings and treatments for the catalog and the specs. Synthetic: a fixed wave, no real data.
import { DAY_MS, HOUR_MS, MINUTE_MS, type ChartReading, type ChartTreatment } from './model';

/** End of every fixture's loaded range (exclusive). */
export const FIXTURE_END = Date.parse('2026-12-21T12:00:00.000Z');

const WAVE: readonly number[] = [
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

/** Readings every `stepMinutes` across `[end - span, end)`, following the wave. */
export function generateReadings(span: number, stepMinutes = 5, end = FIXTURE_END): ChartReading[] {
  const step = stepMinutes * MINUTE_MS;
  const start = end - span;
  const readings: ChartReading[] = [];
  let index = 0;
  for (let at = start; at < end; at += step) {
    const mgdl = WAVE[index % WAVE.length] ?? 110;
    const previous = index > 0 ? (WAVE[(index - 1) % WAVE.length] ?? 110) : mgdl;
    readings.push({ id: `r-${String(index)}`, at, mgdl, direction: directionFor(mgdl - previous) });
    index += 1;
  }
  return readings;
}

export const DAY_START = FIXTURE_END - DAY_MS;
export const TWO_WEEKS_START = FIXTURE_END - 14 * DAY_MS;
export const THREE_HOURS_START = FIXTURE_END - 3 * HOUR_MS;

/** 24 h of 5-minute readings (288). */
export const DAY_READINGS = generateReadings(DAY_MS);
/** 14 days of 5-minute readings (4 032). */
export const TWO_WEEKS_READINGS = generateReadings(14 * DAY_MS);
/** 24 h of 1-minute readings (1 440). */
export const ONE_MINUTE_DAY_READINGS = generateReadings(DAY_MS, 1);
/** 3 h of 5-minute readings (36). */
export const THREE_HOURS_READINGS = generateReadings(3 * HOUR_MS);

export const TREATMENTS: readonly ChartTreatment[] = [
  {
    id: 't-breakfast',
    at: FIXTURE_END - 150 * MINUTE_MS,
    carbs: 45,
    insulin: 4.5,
    notes: 'Breakfast',
  },
  { id: 't-correction', at: FIXTURE_END - 90 * MINUTE_MS, insulin: 1.5 },
  { id: 't-snack', at: FIXTURE_END - 40 * MINUTE_MS, carbs: 15 },
];

export const LONG_NOTE_TREATMENTS: readonly ChartTreatment[] = [
  {
    id: 't-long',
    at: FIXTURE_END - 100 * MINUTE_MS,
    carbs: 35,
    notes:
      'Longer note describing a meal, an outdoor walk and a small infusion set change, which wraps inside the table cell without making the page scroll sideways on narrow screens.',
  },
];

/** A note that looks like markup: shown as text, never parsed. */
export const MARKUP_NOTE_TREATMENTS: readonly ChartTreatment[] = [
  { id: 't-markup', at: FIXTURE_END - 60 * MINUTE_MS, notes: '<b>bold</b><script>x</script>' },
];

/** 3 h with readings 50–110 minutes before the end missing. */
export const GAP_READINGS = THREE_HOURS_READINGS.filter(
  (reading) =>
    reading.at < FIXTURE_END - 110 * MINUTE_MS || reading.at >= FIXTURE_END - 50 * MINUTE_MS,
);

/** 3 h with two sensor error codes and one record without a value: three sensor errors. */
export const SENSOR_ERROR_READINGS: readonly ChartReading[] = THREE_HOURS_READINGS.map(
  (reading, index) =>
    index === 10
      ? { ...reading, mgdl: 12 }
      : index === 11
        ? { ...reading, mgdl: 5 }
        : index === 12
          ? { ...reading, mgdl: null }
          : reading,
);

/** Below (39) and above (401) sensor range. */
export const BELOW_ABOVE_READINGS: readonly ChartReading[] = [
  { id: 'ba-1', at: FIXTURE_END - 150 * MINUTE_MS, mgdl: 39, direction: 'DoubleDown' },
  { id: 'ba-2', at: FIXTURE_END - 100 * MINUTE_MS, mgdl: 112, direction: 'Flat' },
  { id: 'ba-3', at: FIXTURE_END - 50 * MINUTE_MS, mgdl: 401, direction: 'DoubleUp' },
];

export const SINGLE_READING: readonly ChartReading[] = [
  { id: 'single', at: FIXTURE_END - 60 * MINUTE_MS, mgdl: 118, direction: 'Flat' },
];
