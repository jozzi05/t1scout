/**
 * Single place that converts, rounds, classifies and formats glucose values.
 * Values are stored internally in mg/dL and converted only at display time.
 *
 * Nightscout citations refer to `nightscout/cgm-remote-monitor` commit `c6a0d8e` (v15.0.9).
 */

export type GlucoseUnit = 'mg/dL' | 'mmol/L';

/**
 * Conversion factor between mmol/L and mg/dL (Nightscout `lib/constants.json:10`; ADR 0006 §5).
 * Same value as the server's `MGDL_PER_MMOL` by that decision.
 */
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

export type GlucoseReading =
  | { kind: 'value'; mgdl: number; display: number; text: string }
  | { kind: 'below-range' }
  | { kind: 'above-range' }
  | { kind: 'sensor-error'; code: number }
  | { kind: 'none' };

export type DeltaResult = { kind: 'value'; value: number; text: string } | { kind: 'none' };

const numberFormats = new Map<string, Intl.NumberFormat>();

/**
 * A cached number format with fixed fraction digits: building one is far slower than using it, and charts format
 * every reading in the visible window on each frame.
 */
function glucoseNumberFormat(
  locale: string | undefined,
  fractionDigits: number,
  signed: boolean,
): Intl.NumberFormat {
  const key = `${locale ?? ''}|${String(fractionDigits)}|${String(signed)}`;
  let format = numberFormats.get(key);
  if (!format) {
    format = new Intl.NumberFormat(locale, {
      minimumFractionDigits: fractionDigits,
      maximumFractionDigits: fractionDigits,
      ...(signed ? { signDisplay: 'always' as const } : {}),
    });
    numberFormats.set(key, format);
  }
  return format;
}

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
  const text = glucoseNumberFormat(locale, fractionDigits, false).format(display);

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
  const text = glucoseNumberFormat(locale, fractionDigits, true).format(value);

  return { kind: 'value', value, text };
}
