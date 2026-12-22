import {
  classifyGlucose,
  DEFAULT_THRESHOLDS,
  readGlucose,
  readMeterGlucose,
  toDisplay,
  type GlucoseRange,
  type GlucoseUnit,
  type Thresholds,
} from '../../glucose/format';

export interface ChartReading {
  id: string;
  /** Epoch ms. */
  at: number;
  /** mg/dL as stored. `null` is a missing sample. */
  mgdl: number | null;
  type: 'sgv' | 'mbg';
  direction?: string | null;
}

export interface ChartTreatment {
  id: string;
  /** Epoch ms. */
  at: number;
  /** Grams. */
  carbs?: number;
  /** Units. */
  insulin?: number;
  /** User text. Rendered as React text only. */
  notes?: string;
}

export const Y_MIN = 40;
export const Y_MAX = 400;

export interface ChartMargins {
  top: number;
  right: number;
  bottom: number;
  left: number;
}

export interface PlottedSgv {
  id: string;
  at: number;
  x: number;
  y: number;
  range: GlucoseRange;
  edge: 'below' | 'above' | null;
  isLast: boolean;
}

export interface PlottedMbg {
  id: string;
  at: number;
  x: number;
  y: number;
  edge: 'below' | 'above' | null;
}

export type TreatmentMarkerKind = 'carbs' | 'insulin' | 'note';

export interface PlottedTreatment {
  id: string;
  at: number;
  x: number;
  kind: TreatmentMarkerKind;
}

export interface ThresholdLine {
  key: keyof Thresholds;
  mgdl: number;
  y: number;
  dashed: boolean;
}

export interface YTick {
  mgdl: number;
  y: number;
  /** Vertical position for the label; adjusted when close ticks would overlap. */
  labelY: number;
  label: string;
  isThreshold: boolean;
}

export interface XTick {
  at: number;
  x: number;
  label: string;
  isNewDay: boolean;
}

export interface ChartLayout {
  isEmpty: boolean;
  margins: ChartMargins;
  plotLeft: number;
  plotTop: number;
  plotWidth: number;
  plotHeight: number;
  /** Y coordinate of the dedicated treatment marker lane, outside `[plotTop, plotTop + plotHeight]`. */
  treatmentLaneY: number;
  sgvPoints: readonly PlottedSgv[];
  mbgPoints: readonly PlottedMbg[];
  treatmentMarkers: readonly PlottedTreatment[];
  thresholds: readonly ThresholdLine[];
  yTicks: readonly YTick[];
  xTicks: readonly XTick[];
}

export function isInRange(at: number, start: number, end: number): boolean {
  return at >= start && at < end;
}

export function hasTreatmentContent(treatment: ChartTreatment): boolean {
  return (
    (treatment.carbs !== undefined && treatment.carbs > 0) ||
    (treatment.insulin !== undefined && treatment.insulin > 0) ||
    (treatment.notes !== undefined && treatment.notes.trim().length > 0)
  );
}

/**
 * A chart is empty only when `end <= start`, or when no reading (including sensor errors and
 * `null`) and no in-scope treatment lies in `[start, end)`.
 */
export function isChartEmpty(
  readings: readonly ChartReading[],
  treatments: readonly ChartTreatment[],
  start: number,
  end: number,
): boolean {
  if (end <= start) {
    return true;
  }
  const hasReading = readings.some((r) => isInRange(r.at, start, end));
  if (hasReading) {
    return false;
  }
  return !treatments.some((t) => isInRange(t.at, start, end) && hasTreatmentContent(t));
}

export function computeX(
  at: number,
  start: number,
  end: number,
  plotLeft: number,
  plotWidth: number,
): number {
  if (end <= start || plotWidth <= 0) {
    return plotLeft;
  }
  return plotLeft + ((at - start) / (end - start)) * plotWidth;
}

/**
 * Maps mg/dL to plot pixel Y using a linear scale over `[40, 400]`.
 * Clamps values outside the domain to the edges.
 */
export function computeY(mgdl: number, plotTop: number, plotHeight: number): number {
  const clamped = Math.min(Y_MAX, Math.max(Y_MIN, mgdl));
  const ratio = (clamped - Y_MIN) / (Y_MAX - Y_MIN);
  return plotTop + plotHeight - ratio * plotHeight;
}

export function formatTickValue(mgdl: number, unit: GlucoseUnit, locale: string): string {
  const display = toDisplay(mgdl, unit);
  const fractionDigits = unit === 'mmol/L' ? 1 : 0;
  return new Intl.NumberFormat(locale, {
    minimumFractionDigits: fractionDigits,
    maximumFractionDigits: fractionDigits,
  }).format(display);
}

function spreadYTickLabels(
  ticks: YTick[],
  plotTop: number,
  plotBottom: number,
  minGapPx: number,
): void {
  ticks.sort((a, b) => a.y - b.y || Number(b.isThreshold) - Number(a.isThreshold));
  for (const tick of ticks) {
    tick.labelY = tick.y;
  }

  for (let i = 0; i < ticks.length; i += 1) {
    const curr = ticks[i];
    if (curr === undefined) {
      continue;
    }
    if (i === 0) {
      curr.labelY = Math.max(plotTop, curr.labelY);
      continue;
    }
    const prev = ticks[i - 1];
    if (prev !== undefined && curr.labelY - prev.labelY < minGapPx) {
      curr.labelY = prev.labelY + minGapPx;
    }
  }

  const last = ticks[ticks.length - 1];
  if (last !== undefined && last.labelY > plotBottom) {
    last.labelY = plotBottom;
    for (let i = ticks.length - 2; i >= 0; i -= 1) {
      const below = ticks[i + 1];
      const curr = ticks[i];
      if (below !== undefined && curr !== undefined && below.labelY - curr.labelY < minGapPx) {
        curr.labelY = below.labelY - minGapPx;
      }
    }
  }
}

function hasOvercrowdedThresholdLabel(
  ticks: readonly YTick[],
  plotTop: number,
  plotBottom: number,
  minGapPx: number,
): boolean {
  for (let i = 0; i < ticks.length; i += 1) {
    const tick = ticks[i];
    if (tick === undefined) {
      continue;
    }
    if (tick.labelY < plotTop - 0.001 || tick.labelY > plotBottom + 0.001) {
      return true;
    }
    if (tick.isThreshold && Math.abs(tick.labelY - tick.y) > minGapPx + 0.001) {
      return true;
    }
    const prev = i > 0 ? ticks[i - 1] : undefined;
    if (prev !== undefined && tick.labelY - prev.labelY < minGapPx - 0.001) {
      return true;
    }
  }
  return false;
}

export function buildYTicks(
  thresholds: Thresholds,
  unit: GlucoseUnit,
  locale: string,
  plotTop: number,
  plotHeight: number,
  minGapPx: number,
): YTick[] {
  const plotBottom = plotTop + plotHeight;
  const candidates: YTick[] = [
    {
      mgdl: Y_MIN,
      y: computeY(Y_MIN, plotTop, plotHeight),
      labelY: computeY(Y_MIN, plotTop, plotHeight),
      label: '',
      isThreshold: false,
    },
    {
      mgdl: thresholds.bgLow,
      y: computeY(thresholds.bgLow, plotTop, plotHeight),
      labelY: computeY(thresholds.bgLow, plotTop, plotHeight),
      label: '',
      isThreshold: true,
    },
    {
      mgdl: thresholds.bgTargetBottom,
      y: computeY(thresholds.bgTargetBottom, plotTop, plotHeight),
      labelY: computeY(thresholds.bgTargetBottom, plotTop, plotHeight),
      label: '',
      isThreshold: true,
    },
    {
      mgdl: thresholds.bgTargetTop,
      y: computeY(thresholds.bgTargetTop, plotTop, plotHeight),
      labelY: computeY(thresholds.bgTargetTop, plotTop, plotHeight),
      label: '',
      isThreshold: true,
    },
    {
      mgdl: thresholds.bgHigh,
      y: computeY(thresholds.bgHigh, plotTop, plotHeight),
      labelY: computeY(thresholds.bgHigh, plotTop, plotHeight),
      label: '',
      isThreshold: true,
    },
    {
      mgdl: Y_MAX,
      y: computeY(Y_MAX, plotTop, plotHeight),
      labelY: computeY(Y_MAX, plotTop, plotHeight),
      label: '',
      isThreshold: false,
    },
  ];

  for (const tick of candidates) {
    tick.label = formatTickValue(tick.mgdl, unit, locale);
  }

  // Keep all distinct threshold ticks; drop domain edges that collide with a threshold.
  candidates.sort((a, b) => a.mgdl - b.mgdl || Number(b.isThreshold) - Number(a.isThreshold));

  const kept: YTick[] = [];
  for (const candidate of candidates) {
    const collidingIndex = kept.findIndex((existing) =>
      candidate.isThreshold && existing.isThreshold
        ? existing.mgdl === candidate.mgdl
        : Math.abs(existing.y - candidate.y) < minGapPx,
    );
    if (collidingIndex === -1) {
      kept.push(candidate);
      continue;
    }
    const existing = kept[collidingIndex];
    if (existing !== undefined && !existing.isThreshold && candidate.isThreshold) {
      kept[collidingIndex] = candidate;
    }
  }

  // Nudge colliding labels within [plotTop, plotBottom]; if stacked thresholds still crowd or
  // push a label far from its own line, drop domain-edge ticks first.
  spreadYTickLabels(kept, plotTop, plotBottom, minGapPx);
  while (hasOvercrowdedThresholdLabel(kept, plotTop, plotBottom, minGapPx)) {
    const edgeIndex = kept.findIndex((t) => !t.isThreshold);
    if (edgeIndex === -1) {
      break;
    }
    let dropIndex = edgeIndex;
    let worstDisplacement = -1;
    for (let i = 0; i < kept.length; i += 1) {
      const tick = kept[i];
      if (tick === undefined || tick.isThreshold) {
        continue;
      }
      const displacement = Math.abs(tick.labelY - tick.y);
      if (displacement > worstDisplacement) {
        worstDisplacement = displacement;
        dropIndex = i;
      }
    }
    kept.splice(dropIndex, 1);
    spreadYTickLabels(kept, plotTop, plotBottom, minGapPx);
  }

  kept.sort((a, b) => a.mgdl - b.mgdl);
  return kept;
}

const X_STEP_CANDIDATES = [30, 60, 120, 180, 360, 720] as const;

export function chooseXTickStepMinutes(
  spanMs: number,
  plotWidth: number,
  rootFontSize: number,
): number {
  const spanMinutes = spanMs / 60_000;
  const minLabelWidth = Math.max(48, rootFontSize * 4.5);
  const maxLabels = Math.max(2, Math.floor(plotWidth / minLabelWidth));
  for (const step of X_STEP_CANDIDATES) {
    if (Math.floor(spanMinutes / step) + 1 <= maxLabels) {
      return step;
    }
  }
  return X_STEP_CANDIDATES[X_STEP_CANDIDATES.length - 1] ?? 720;
}

function sameLocalDay(a: Date, b: Date): boolean {
  return (
    a.getFullYear() === b.getFullYear() &&
    a.getMonth() === b.getMonth() &&
    a.getDate() === b.getDate()
  );
}

/**
 * Generates local-time X axis ticks aligned to whole local hours (or 30-minute marks when
 * `stepMinutes === 30`). During DST transitions, advancing local `Date` components keeps ticks
 * on round local hours; tests do not assert DST because Vitest does not pin `timezoneId`.
 */
export function buildXTicks(
  start: number,
  end: number,
  stepMinutes: number,
  locale: string,
  plotLeft: number,
  plotWidth: number,
): XTick[] {
  if (end <= start || stepMinutes <= 0 || plotWidth <= 0) {
    return [];
  }

  const timeFormatter = new Intl.DateTimeFormat(locale, {
    hour: 'numeric',
    minute: '2-digit',
  });
  const dayTimeFormatter = new Intl.DateTimeFormat(locale, {
    month: 'short',
    day: 'numeric',
    hour: 'numeric',
    minute: '2-digit',
  });

  const cursor = new Date(start);
  cursor.setSeconds(0, 0);

  if (stepMinutes === 30) {
    const minutes = cursor.getMinutes();
    if (minutes > 0 && minutes < 30) {
      cursor.setMinutes(30);
    } else if (minutes > 30) {
      cursor.setHours(cursor.getHours() + 1, 0, 0, 0);
    }
  } else {
    const stepHours = stepMinutes / 60;
    if (cursor.getMinutes() > 0 || cursor.getTime() < start) {
      cursor.setHours(cursor.getHours() + 1, 0, 0, 0);
    }
    const rem = cursor.getHours() % stepHours;
    if (rem !== 0) {
      cursor.setHours(cursor.getHours() + (stepHours - rem), 0, 0, 0);
    }
  }

  if (cursor.getTime() < start) {
    cursor.setMinutes(cursor.getMinutes() + stepMinutes);
  }

  const ticks: XTick[] = [];
  let prevDate = new Date(start);
  let lastTime = start - 1;
  const maxTicks = 200;

  while (cursor.getTime() < end && ticks.length < maxTicks) {
    const at = cursor.getTime();
    if (at <= lastTime) {
      cursor.setMinutes(cursor.getMinutes() + stepMinutes);
      continue;
    }
    lastTime = at;
    const isNewDay = !sameLocalDay(prevDate, cursor);
    const label = isNewDay ? dayTimeFormatter.format(cursor) : timeFormatter.format(cursor);
    ticks.push({
      at,
      x: computeX(at, start, end, plotLeft, plotWidth),
      label,
      isNewDay,
    });
    prevDate = new Date(at);
    cursor.setMinutes(cursor.getMinutes() + stepMinutes);
  }

  return ticks;
}

export interface BuildLayoutInput {
  readings: readonly ChartReading[];
  treatments: readonly ChartTreatment[];
  start: number;
  end: number;
  unit: GlucoseUnit;
  thresholds?: Thresholds;
  width: number;
  height: number;
  locale: string;
  rootFontSize?: number;
}

export function buildLayout({
  readings,
  treatments,
  start,
  end,
  unit,
  thresholds = DEFAULT_THRESHOLDS,
  width,
  height,
  locale,
  rootFontSize = 16,
}: BuildLayoutInput): ChartLayout {
  const isEmpty = isChartEmpty(readings, treatments, start, end);
  const inRangeTreatments = treatments
    .filter((t) => isInRange(t.at, start, end) && hasTreatmentContent(t))
    .slice()
    .sort((a, b) => a.at - b.at);
  const treatmentLaneHeight = inRangeTreatments.length > 0 ? Math.round(rootFontSize * 1.25) : 0;
  const margins: ChartMargins = {
    top: Math.round(rootFontSize * 2.0),
    right: Math.round(rootFontSize * 0.75),
    bottom: Math.round(rootFontSize * 2.0) + treatmentLaneHeight,
    left: Math.round(rootFontSize * 3.0),
  };
  const plotLeft = margins.left;
  const plotTop = margins.top;
  const plotWidth = Math.max(0, width - margins.left - margins.right);
  const plotHeight = Math.max(0, height - margins.top - margins.bottom);
  const treatmentLaneY = plotTop + plotHeight + Math.round(rootFontSize * 2.45);

  if (isEmpty) {
    return {
      isEmpty: true,
      margins,
      plotLeft,
      plotTop,
      plotWidth,
      plotHeight,
      treatmentLaneY,
      sgvPoints: [],
      mbgPoints: [],
      treatmentMarkers: [],
      thresholds: [],
      yTicks: [],
      xTicks: [],
    };
  }

  const inRangeReadings = readings
    .filter((r) => isInRange(r.at, start, end))
    .slice()
    .sort((a, b) => a.at - b.at);

  const sgvPoints: PlottedSgv[] = [];
  const mbgPoints: PlottedMbg[] = [];

  for (const reading of inRangeReadings) {
    const x = computeX(reading.at, start, end, plotLeft, plotWidth);

    if (reading.type === 'mbg') {
      // Meter (MBG) values 1–38 are real low blood glucose measurements, not CGM sensor-error codes.
      const parsedMeter = readMeterGlucose(reading.mgdl, unit, locale);
      if (parsedMeter.kind !== 'value') {
        continue;
      }
      const edge: 'below' | 'above' | null =
        parsedMeter.mgdl < Y_MIN ? 'below' : parsedMeter.mgdl > Y_MAX ? 'above' : null;
      const mbgMgdl = edge === 'below' ? Y_MIN : edge === 'above' ? Y_MAX : parsedMeter.mgdl;
      mbgPoints.push({
        id: reading.id,
        at: reading.at,
        x,
        y: computeY(mbgMgdl, plotTop, plotHeight),
        edge,
      });
      continue;
    }

    const parsed = readGlucose(reading.mgdl, unit, locale);
    if (parsed.kind === 'none' || parsed.kind === 'sensor-error') {
      continue;
    }

    if (parsed.kind === 'below-range') {
      sgvPoints.push({
        id: reading.id,
        at: reading.at,
        x,
        y: computeY(Y_MIN, plotTop, plotHeight),
        range: 'urgent-low',
        edge: 'below',
        isLast: false,
      });
    } else if (parsed.kind === 'above-range') {
      sgvPoints.push({
        id: reading.id,
        at: reading.at,
        x,
        y: computeY(Y_MAX, plotTop, plotHeight),
        range: 'urgent-high',
        edge: 'above',
        isLast: false,
      });
    } else {
      sgvPoints.push({
        id: reading.id,
        at: reading.at,
        x,
        y: computeY(parsed.mgdl, plotTop, plotHeight),
        range: classifyGlucose(parsed.mgdl, unit, thresholds),
        edge: null,
        isLast: false,
      });
    }
  }

  const lastSgv = sgvPoints[sgvPoints.length - 1];
  if (lastSgv !== undefined) {
    lastSgv.isLast = true;
  }

  const treatmentMarkers: PlottedTreatment[] = [];
  for (const treatment of inRangeTreatments) {
    const x = computeX(treatment.at, start, end, plotLeft, plotWidth);
    if (treatment.carbs !== undefined && treatment.carbs > 0) {
      treatmentMarkers.push({ id: `${treatment.id}-carbs`, at: treatment.at, x, kind: 'carbs' });
    }
    if (treatment.insulin !== undefined && treatment.insulin > 0) {
      treatmentMarkers.push({
        id: `${treatment.id}-insulin`,
        at: treatment.at,
        x,
        kind: 'insulin',
      });
    }
    if (treatment.notes !== undefined && treatment.notes.trim().length > 0) {
      treatmentMarkers.push({ id: `${treatment.id}-note`, at: treatment.at, x, kind: 'note' });
    }
  }

  const thresholdLines: ThresholdLine[] = [
    {
      key: 'bgLow',
      mgdl: thresholds.bgLow,
      y: computeY(thresholds.bgLow, plotTop, plotHeight),
      dashed: true,
    },
    {
      key: 'bgTargetBottom',
      mgdl: thresholds.bgTargetBottom,
      y: computeY(thresholds.bgTargetBottom, plotTop, plotHeight),
      dashed: false,
    },
    {
      key: 'bgTargetTop',
      mgdl: thresholds.bgTargetTop,
      y: computeY(thresholds.bgTargetTop, plotTop, plotHeight),
      dashed: false,
    },
    {
      key: 'bgHigh',
      mgdl: thresholds.bgHigh,
      y: computeY(thresholds.bgHigh, plotTop, plotHeight),
      dashed: true,
    },
  ];

  const minGapPx = Math.max(12, rootFontSize * 1.1);
  const yTicks = buildYTicks(thresholds, unit, locale, plotTop, plotHeight, minGapPx);
  const stepMinutes = chooseXTickStepMinutes(end - start, plotWidth, rootFontSize);
  const xTicks = buildXTicks(start, end, stepMinutes, locale, plotLeft, plotWidth);

  return {
    isEmpty: false,
    margins,
    plotLeft,
    plotTop,
    plotWidth,
    plotHeight,
    treatmentLaneY,
    sgvPoints,
    mbgPoints,
    treatmentMarkers,
    thresholds: thresholdLines,
    yTicks,
    xTicks,
  };
}
