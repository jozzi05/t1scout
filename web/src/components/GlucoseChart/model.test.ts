import { describe, expect, test } from 'vitest';

import { DEFAULT_THRESHOLDS } from '../../glucose/format';
import {
  availablePresets,
  carryWindow,
  countInWindow,
  DAY_MS,
  gapLimit,
  glucoseScaleMax,
  HOUR_MS,
  lineData,
  MINUTE_MS,
  nightBands,
  plotPoints,
  rangeStops,
  rangeRuns,
  shiftWindow,
  showsMarks,
  sortedInWindow,
  windowEndingAt,
  windowLimits,
  zoomWindow,
  type ChartReading,
} from './model';

const loaded = { start: 0, end: DAY_MS };

function reading(id: string, at: number, mgdl: number | null): ChartReading {
  return { id, at, mgdl };
}

describe('windows', () => {
  test('sortedInWindow keeps [start, end) in time order', () => {
    const items = [{ at: 20 }, { at: 0 }, { at: 30 }, { at: 10 }];
    expect(sortedInWindow(items, { start: 0, end: 30 })).toEqual([
      { at: 0 },
      { at: 10 },
      { at: 20 },
    ]);
  });

  test('availablePresets lists only presets that fit the loaded range', () => {
    expect(availablePresets({ start: 0, end: 3 * HOUR_MS })).toEqual(['3h']);
    expect(availablePresets(loaded)).toEqual(['3h', '24h']);
    expect(availablePresets({ start: 0, end: 14 * DAY_MS })).toEqual(['3h', '24h', '14d']);
  });

  test('windowEndingAt never starts before the loaded range', () => {
    expect(windowEndingAt(3 * HOUR_MS, loaded)).toEqual({
      start: DAY_MS - 3 * HOUR_MS,
      end: DAY_MS,
    });
    expect(windowEndingAt(14 * DAY_MS, loaded)).toEqual(loaded);
  });

  test('shiftWindow moves by half the span and stops at the loaded edges', () => {
    const window = { start: 12 * HOUR_MS, end: 15 * HOUR_MS };
    expect(shiftWindow(window, -1, loaded)).toEqual({
      start: 10.5 * HOUR_MS,
      end: 13.5 * HOUR_MS,
    });
    expect(shiftWindow({ start: HOUR_MS, end: 4 * HOUR_MS }, -1, loaded)).toEqual({
      start: 0,
      end: 3 * HOUR_MS,
    });
    expect(shiftWindow({ start: 20 * HOUR_MS, end: DAY_MS }, 1, loaded)).toEqual({
      start: 20 * HOUR_MS,
      end: DAY_MS,
    });
  });

  test('zoomWindow halves or doubles around the centre within 30 minutes and the loaded range', () => {
    const window = { start: 10 * HOUR_MS, end: 14 * HOUR_MS };
    expect(zoomWindow(window, 'in', loaded)).toEqual({ start: 11 * HOUR_MS, end: 13 * HOUR_MS });
    expect(zoomWindow(window, 'out', loaded)).toEqual({ start: 8 * HOUR_MS, end: 16 * HOUR_MS });
    expect(zoomWindow({ start: 0, end: 40 * MINUTE_MS }, 'in', loaded)).toEqual({
      start: 5 * MINUTE_MS,
      end: 35 * MINUTE_MS,
    });
    expect(zoomWindow({ start: 0, end: 16 * HOUR_MS }, 'out', loaded)).toEqual(loaded);
  });

  test('carryWindow keeps the window when the range moves, and follows the end when it showed the end', () => {
    const next = { start: 5 * MINUTE_MS, end: DAY_MS + 5 * MINUTE_MS };
    const earlier = { start: 10 * HOUR_MS, end: 13 * HOUR_MS };
    expect(carryWindow(earlier, loaded, next)).toEqual(earlier);
    expect(carryWindow({ start: 21 * HOUR_MS, end: DAY_MS }, loaded, next)).toEqual({
      start: 21 * HOUR_MS + 5 * MINUTE_MS,
      end: DAY_MS + 5 * MINUTE_MS,
    });
    expect(carryWindow({ start: 0, end: HOUR_MS }, loaded, next)).toEqual({
      start: 5 * MINUTE_MS,
      end: HOUR_MS + 5 * MINUTE_MS,
    });
    expect(carryWindow(loaded, loaded, { start: 0, end: 3 * HOUR_MS })).toEqual({
      start: 0,
      end: 3 * HOUR_MS,
    });
  });

  test('windowLimits reports the edges, the shortest span and the whole range', () => {
    expect(windowLimits(loaded, loaded)).toEqual({
      atStart: true,
      atEnd: true,
      atMinSpan: false,
      showsAll: true,
    });
    expect(windowLimits({ start: HOUR_MS, end: HOUR_MS + 30 * MINUTE_MS }, loaded)).toEqual({
      atStart: false,
      atEnd: false,
      atMinSpan: true,
      showsAll: false,
    });
  });
});

describe('plot data', () => {
  const points = plotPoints(
    [
      reading('a', 0, 39),
      reading('b', 5 * MINUTE_MS, 120),
      reading('c', 10 * MINUTE_MS, 5),
      reading('d', 15 * MINUTE_MS, null),
      reading('e', 20 * MINUTE_MS, 401),
      reading('f', 60 * MINUTE_MS, 200),
    ],
    'mg/dL',
    DEFAULT_THRESHOLDS,
  );

  test('plotPoints puts below/above sensor range on the scale edges and skips errors', () => {
    expect(points.map(({ id, y, range }) => ({ id, y, range }))).toEqual([
      { id: 'a', y: 40, range: 'urgent-low' },
      { id: 'b', y: 120, range: 'in-range' },
      { id: 'e', y: 400, range: 'urgent-high' },
      { id: 'f', y: 200, range: 'high' },
    ]);
  });

  test('countInWindow counts ascending times in [start, end)', () => {
    expect(countInWindow([0, 5, 10, 15], { start: 5, end: 15 })).toBe(2);
  });

  test('showsMarks needs room for every mark', () => {
    expect(showsMarks(36, 1200)).toBe(true);
    expect(showsMarks(288, 1200)).toBe(false);
    expect(showsMarks(0, 1200)).toBe(false);
  });

  test('gapLimit is 2.5 times the median step', () => {
    expect(gapLimit([0, 5, 10, 15, 60])).toBe(12.5);
    expect(gapLimit([0])).toBe(Number.POSITIVE_INFINITY);
  });

  test('lineData breaks the line at gaps', () => {
    expect(lineData(points, 12.5 * MINUTE_MS)).toEqual([
      [0, 5 * MINUTE_MS, 5 * MINUTE_MS + 1, 20 * MINUTE_MS, 20 * MINUTE_MS + 1, 60 * MINUTE_MS],
      [40, 120, null, 400, null, 200],
    ]);
    expect(lineData([], 12.5 * MINUTE_MS)).toEqual([[], []]);
  });

  test('rangeRuns reach the next reading except across a gap', () => {
    expect(rangeRuns(points, 12.5 * MINUTE_MS)).toEqual([
      { start: 0, end: 5 * MINUTE_MS, range: 'urgent-low' },
      { start: 5 * MINUTE_MS, end: 5 * MINUTE_MS, range: 'in-range' },
      { start: 20 * MINUTE_MS, end: 20 * MINUTE_MS, range: 'urgent-high' },
      { start: 60 * MINUTE_MS, end: 60 * MINUTE_MS, range: 'high' },
    ]);
  });

  test('glucoseScaleMax leaves room above the data and the urgent-high limit', () => {
    expect(glucoseScaleMax([], 260)).toBe(280);
    expect(glucoseScaleMax(points, 260)).toBe(400);
    expect(glucoseScaleMax([{ id: 'x', at: 0, y: 390, range: 'urgent-high' }], 260)).toBe(400);
    expect(glucoseScaleMax([{ id: 'x', at: 0, y: 270, range: 'urgent-high' }], 260)).toBe(300);
  });
});

describe('plot decoration', () => {
  test('nightBands covers 22:00 to 06:00 local time, clipped to the loaded range', () => {
    const start = new Date(2026, 4, 10, 12).getTime();
    const end = new Date(2026, 4, 12, 3).getTime();
    expect(nightBands({ start, end })).toEqual([
      { start: new Date(2026, 4, 10, 22).getTime(), end: new Date(2026, 4, 11, 6).getTime() },
      { start: new Date(2026, 4, 11, 22).getTime(), end },
    ]);
    expect(
      nightBands({
        start: new Date(2026, 4, 10, 7).getTime(),
        end: new Date(2026, 4, 10, 21).getTime(),
      }),
    ).toEqual([]);
  });

  test('rangeStops colour each range between its thresholds, top of the scale first', () => {
    const stops = rangeStops(DEFAULT_THRESHOLDS, 40, 400);
    const at = (mgdl: number) => (400 - mgdl) / 360;
    expect(stops).toEqual([
      { offset: 0, range: 'urgent-high' },
      { offset: at(260), range: 'urgent-high' },
      { offset: at(260), range: 'high' },
      { offset: at(180), range: 'high' },
      { offset: at(180), range: 'in-range' },
      { offset: at(80), range: 'in-range' },
      { offset: at(80), range: 'low' },
      { offset: at(55), range: 'low' },
      { offset: at(55), range: 'urgent-low' },
      { offset: 1, range: 'urgent-low' },
    ]);
  });
});
