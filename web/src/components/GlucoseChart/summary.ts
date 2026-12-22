import {
  ABOVE_RANGE_MGDL,
  BELOW_RANGE_MGDL,
  readGlucose,
  type GlucoseUnit,
} from '../../glucose/format';
import { isInRange, type ChartReading } from './layout';

export type SummaryEndpoint =
  { kind: 'value'; mgdl: number } | { kind: 'below-range' } | { kind: 'above-range' };

export interface ChartSummary {
  /** Valid SGV readings (`value`, `below-range`, `above-range`). Excludes errors, `null`, and MBG. */
  readingCount: number;
  /** SGV sensor errors and missing (`null`) samples in range. */
  sensorErrorCount: number;
  /** MBG meter readings in range. Never counted in `readingCount`, `first`, `last`, `lowest`, or `highest`. */
  meterCount: number;
  hasSensorReadings: boolean;
  first: SummaryEndpoint | null;
  last: SummaryEndpoint | null;
  /** Epoch ms of the last valid SGV reading. Never MBG. */
  lastAt: number | null;
  lowest: SummaryEndpoint | null;
  highest: SummaryEndpoint | null;
}

function endpointRank(endpoint: SummaryEndpoint): number {
  switch (endpoint.kind) {
    case 'below-range':
      return 0;
    case 'above-range':
      return Number.POSITIVE_INFINITY;
    case 'value':
      return endpoint.mgdl;
  }
}

export function endpointToMgdl(endpoint: SummaryEndpoint): number {
  switch (endpoint.kind) {
    case 'below-range':
      return BELOW_RANGE_MGDL;
    case 'above-range':
      return ABOVE_RANGE_MGDL;
    case 'value':
      return endpoint.mgdl;
  }
}

export function buildSummary(
  readings: readonly ChartReading[],
  start: number,
  end: number,
  unit: GlucoseUnit,
  locale: string,
): ChartSummary {
  if (end <= start) {
    return {
      readingCount: 0,
      sensorErrorCount: 0,
      meterCount: 0,
      hasSensorReadings: false,
      first: null,
      last: null,
      lastAt: null,
      lowest: null,
      highest: null,
    };
  }

  const sorted = readings
    .filter((r) => isInRange(r.at, start, end))
    .slice()
    .sort((a, b) => a.at - b.at);

  let readingCount = 0;
  let sensorErrorCount = 0;
  let meterCount = 0;
  let first: SummaryEndpoint | null = null;
  let last: SummaryEndpoint | null = null;
  let lastAt: number | null = null;
  let lowest: SummaryEndpoint | null = null;
  let highest: SummaryEndpoint | null = null;

  for (const reading of sorted) {
    if (reading.type === 'mbg') {
      meterCount += 1;
      continue;
    }

    const parsed = readGlucose(reading.mgdl, unit, locale);
    if (parsed.kind === 'none' || parsed.kind === 'sensor-error') {
      sensorErrorCount += 1;
      continue;
    }

    const endpoint: SummaryEndpoint =
      parsed.kind === 'below-range'
        ? { kind: 'below-range' }
        : parsed.kind === 'above-range'
          ? { kind: 'above-range' }
          : { kind: 'value', mgdl: parsed.mgdl };

    readingCount += 1;
    if (first === null) {
      first = endpoint;
    }
    last = endpoint;
    lastAt = reading.at;

    const rank = endpointRank(endpoint);
    if (lowest === null || rank < endpointRank(lowest)) {
      lowest = endpoint;
    }
    if (highest === null || rank > endpointRank(highest)) {
      highest = endpoint;
    }
  }

  return {
    readingCount,
    sensorErrorCount,
    meterCount,
    hasSensorReadings: readingCount > 0,
    first,
    last,
    lastAt,
    lowest,
    highest,
  };
}

export function spansMultipleLocalDays(start: number, end: number): boolean {
  const startDate = new Date(start);
  const endDate = new Date(Math.max(start, end - 1));
  return (
    startDate.getFullYear() !== endDate.getFullYear() ||
    startDate.getMonth() !== endDate.getMonth() ||
    startDate.getDate() !== endDate.getDate()
  );
}
