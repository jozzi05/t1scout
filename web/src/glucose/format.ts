/**
 * Single place that converts, rounds, classifies and formats glucose values.
 * Values are stored internally in mg/dL and converted only at display time.
 *
 * Nightscout citations refer to `nightscout/cgm-remote-monitor` commit `c6a0d8e` (v15.0.9).
 */

export type GlucoseUnit = 'mg/dL' | 'mmol/L';

/** Conversion factor between mmol/L and mg/dL (`lib/constants.json:10`). */
export const MMOL_TO_MGDL = 18.01559;

export type GlucoseRange = 'urgent-low' | 'low' | 'in-range' | 'high' | 'urgent-high';

/** Thresholds in mg/dL, using Nightscout setting names (`lib/settings.js:41-44`). */
export interface Thresholds {
  bgLow: number;
  bgTargetBottom: number;
  bgTargetTop: number;
  bgHigh: number;
}

/** Default thresholds in mg/dL (`lib/settings.js:41-44`). */
export const DEFAULT_THRESHOLDS: Thresholds = {
  bgLow: 55,
  bgTargetBottom: 80,
  bgTargetTop: 180,
  bgHigh: 260,
};

/** Canonical mg/dL sentinel passed to `readGlucose` for values below 40 mg/dL (`LOW`). */
export const BELOW_RANGE_MGDL = 39;

/** Canonical mg/dL sentinel passed to `readGlucose` for values above 400 mg/dL (`HIGH`). */
export const ABOVE_RANGE_MGDL = 401;

export type GlucoseReading =
  | { kind: 'value'; mgdl: number; display: number; text: string }
  | { kind: 'below-range' }
  | { kind: 'above-range' }
  | { kind: 'sensor-error'; code: number }
  | { kind: 'none' };

export type DeltaResult = { kind: 'value'; value: number; text: string } | { kind: 'none' };

/**
 * Converts mg/dL to the display unit using Nightscout's single rounding path:
 * mg/dL rounds to integer (`lib/sandbox.js:304`), mmol/L rounds to 1 decimal (`lib/units.js:5-7`).
 */
export function toDisplay(mgdl: number, unit: GlucoseUnit): number {
  if (unit === 'mmol/L') {
    return Math.round((mgdl / MMOL_TO_MGDL) * 10) / 10;
  }
  return Math.round(mgdl);
}

/**
 * Interprets a raw mg/dL value into a displayable reading without throwing.
 * - null, undefined, NaN, non-finite, <= 0: `none`
 * - 0 < mgdl < 39: `sensor-error` (`lib/plugins/errorcodes.js:13-22`)
 * - 39 <= mgdl < 40: `below-range` (`lib/client/index.js:544`)
 * - mgdl > 400: `above-range`
 * - 40 <= mgdl <= 400: formatted `value`
 *
 * `Intl.NumberFormat` only formats the pre-rounded value; it never rounds.
 */
export function readGlucose(
  mgdl: number | null | undefined,
  unit: GlucoseUnit,
  locale?: string,
): GlucoseReading {
  if (mgdl == null || !Number.isFinite(mgdl) || mgdl <= 0) {
    return { kind: 'none' };
  }
  if (mgdl < 39) {
    return { kind: 'sensor-error', code: Math.trunc(mgdl) };
  }
  if (mgdl < 40) {
    return { kind: 'below-range' };
  }
  if (mgdl > 400) {
    return { kind: 'above-range' };
  }

  const display = toDisplay(mgdl, unit);
  const fractionDigits = unit === 'mmol/L' ? 1 : 0;
  const text = new Intl.NumberFormat(locale, {
    minimumFractionDigits: fractionDigits,
    maximumFractionDigits: fractionDigits,
  }).format(display);

  return { kind: 'value', mgdl, display, text };
}

/**
 * Interprets a raw mg/dL meter (MBG) value without applying CGM sensor-error codes or
 * sensor range caps (40–400 mg/dL).
 * - null, undefined, NaN, non-finite, <= 0: `none`
 * - > 0: formatted `value`
 *
 * `Intl.NumberFormat` only formats the pre-rounded value; it never rounds.
 */
export function readMeterGlucose(
  mgdl: number | null | undefined,
  unit: GlucoseUnit,
  locale?: string,
): GlucoseReading {
  if (mgdl == null || !Number.isFinite(mgdl) || mgdl <= 0) {
    return { kind: 'none' };
  }

  const display = toDisplay(mgdl, unit);
  const fractionDigits = unit === 'mmol/L' ? 1 : 0;
  const text = new Intl.NumberFormat(locale, {
    minimumFractionDigits: fractionDigits,
    maximumFractionDigits: fractionDigits,
  }).format(display);

  return { kind: 'value', mgdl, display, text };
}

/**
 * Classifies a glucose value strictly against thresholds, comparing values rounded in the
 * display unit on both sides (Nightscout `sbx.scaleMgdl` / `lib/plugins/simplealarms.js:21-67`).
 * A reading equal to a threshold belongs to the less severe band.
 */
export function classifyGlucose(
  mgdl: number,
  unit: GlucoseUnit,
  thresholds: Thresholds = DEFAULT_THRESHOLDS,
): GlucoseRange {
  const value = toDisplay(mgdl, unit);
  if (value > toDisplay(thresholds.bgHigh, unit)) {
    return 'urgent-high';
  }
  if (value > toDisplay(thresholds.bgTargetTop, unit)) {
    return 'high';
  }
  if (value < toDisplay(thresholds.bgLow, unit)) {
    return 'urgent-low';
  }
  if (value < toDisplay(thresholds.bgTargetBottom, unit)) {
    return 'low';
  }
  return 'in-range';
}

function isPlainReading(mgdl: number | null | undefined): mgdl is number {
  return mgdl != null && Number.isFinite(mgdl) && mgdl >= 40 && mgdl <= 400;
}

/**
 * Formats the delta between two readings with an explicit sign (`+0` / `+0.0` for zero).
 * Returns `{ kind: 'none' }` when either reading is not a plain value (40..400 mg/dL).
 * mg/dL delta is `Math.round(current - previous)` (`lib/plugins/bgnow.js:169`);
 * mmol/L delta is the rounded difference of displayed values (`lib/plugins/bgnow.js:171-173`).
 */
export function formatDelta(
  currentMgdl: number | null | undefined,
  previousMgdl: number | null | undefined,
  unit: GlucoseUnit,
  locale?: string,
): DeltaResult {
  if (!isPlainReading(currentMgdl) || !isPlainReading(previousMgdl)) {
    return { kind: 'none' };
  }

  const isMmol = unit === 'mmol/L';
  const raw = isMmol
    ? Math.round((toDisplay(currentMgdl, 'mmol/L') - toDisplay(previousMgdl, 'mmol/L')) * 10) / 10
    : Math.round(currentMgdl - previousMgdl);
  const value = Object.is(raw, -0) ? 0 : raw;
  const fractionDigits = isMmol ? 1 : 0;
  const text = new Intl.NumberFormat(locale, {
    minimumFractionDigits: fractionDigits,
    maximumFractionDigits: fractionDigits,
    signDisplay: 'always',
  }).format(value);

  return { kind: 'value', value, text };
}
