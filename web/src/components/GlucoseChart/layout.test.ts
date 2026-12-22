import { describe, expect, test } from 'vitest';

import { DEFAULT_THRESHOLDS, toDisplay, type Thresholds } from '../../glucose/format';
import {
  buildLayout,
  buildXTicks,
  buildYTicks,
  chooseXTickStepMinutes,
  computeX,
  computeY,
  isChartEmpty,
  Y_MAX,
  Y_MIN,
  type ChartReading,
  type ChartTreatment,
} from './layout';

const MIN = 60_000;
const HOUR = 60 * MIN;
const START = Date.parse('2026-12-21T08:00:00.000Z');
const END = START + 3 * HOUR;

describe('GlucoseChart layout', () => {
  test('maps start to left edge and end to right edge', () => {
    expect(computeX(START, START, END, 48, 300)).toBe(48);
    expect(computeX(END, START, END, 48, 300)).toBe(348);
    expect(computeX(START + 90 * MIN, START, END, 48, 300)).toBe(198);
  });

  test('drops points outside [start, end) with end exclusive', () => {
    const readings: ChartReading[] = [
      { id: 'before', at: START - 1, mgdl: 100, type: 'sgv' },
      { id: 'at-start', at: START, mgdl: 110, type: 'sgv' },
      { id: 'inside', at: START + HOUR, mgdl: 120, type: 'sgv' },
      { id: 'at-end', at: END, mgdl: 130, type: 'sgv' },
    ];

    const layout = buildLayout({
      readings,
      treatments: [],
      start: START,
      end: END,
      unit: 'mg/dL',
      width: 600,
      height: 300,
      locale: 'en',
    });

    expect(layout.sgvPoints.map((p) => p.id)).toEqual(['at-start', 'inside']);
  });

  test('maps Y domain edges to bottom and top, and flags below/above-range as edge points', () => {
    expect(computeY(Y_MIN, 20, 200)).toBe(220);
    expect(computeY(Y_MAX, 20, 200)).toBe(20);

    const layout = buildLayout({
      readings: [
        { id: 'low-edge', at: START + 10 * MIN, mgdl: 39, type: 'sgv' },
        { id: 'mid', at: START + 20 * MIN, mgdl: 220, type: 'sgv' },
        { id: 'high-edge', at: START + 30 * MIN, mgdl: 401, type: 'sgv' },
      ],
      treatments: [],
      start: START,
      end: END,
      unit: 'mg/dL',
      width: 600,
      height: 300,
      locale: 'en',
    });

    expect(layout.sgvPoints[0]?.edge).toBe('below');
    expect(layout.sgvPoints[0]?.y).toBe(computeY(Y_MIN, layout.plotTop, layout.plotHeight));
    expect(layout.sgvPoints[1]?.edge).toBeNull();
    expect(layout.sgvPoints[2]?.edge).toBe('above');
    expect(layout.sgvPoints[2]?.y).toBe(computeY(Y_MAX, layout.plotTop, layout.plotHeight));
  });

  test.each([
    ['default mg/dL', DEFAULT_THRESHOLDS, 'mg/dL', 'en', ['40', '55', '80', '180', '260', '400']],
    [
      'custom mg/dL',
      { bgLow: 70, bgTargetBottom: 90, bgTargetTop: 160, bgHigh: 250 },
      'mg/dL',
      'en',
      ['40', '70', '90', '160', '250', '400'],
    ],
  ] as const)(
    'builds Y ticks with domain ends and four thresholds (%s)',
    (_label, thresholds: Thresholds, unit, locale, expectedLabels) => {
      const ticks = buildYTicks(thresholds, unit, locale, 20, 400, 14);
      expect(ticks.map((t) => t.label)).toEqual(expectedLabels);
    },
  );

  test('formats Y tick labels using toDisplay in mmol/L and decimal comma in pl', () => {
    const enTicks = buildYTicks(DEFAULT_THRESHOLDS, 'mmol/L', 'en', 20, 400, 14);
    const plTicks = buildYTicks(DEFAULT_THRESHOLDS, 'mmol/L', 'pl', 20, 400, 14);

    const expectedEn = [40, 55, 80, 180, 260, 400].map((v) =>
      new Intl.NumberFormat('en', { minimumFractionDigits: 1, maximumFractionDigits: 1 }).format(
        toDisplay(v, 'mmol/L'),
      ),
    );
    const expectedPl = [40, 55, 80, 180, 260, 400].map((v) =>
      new Intl.NumberFormat('pl', { minimumFractionDigits: 1, maximumFractionDigits: 1 }).format(
        toDisplay(v, 'mmol/L'),
      ),
    );

    expect(enTicks.map((t) => t.label)).toEqual(expectedEn);
    expect(plTicks.map((t) => t.label)).toEqual(expectedPl);
    expect(plTicks.some((t) => t.label.includes(','))).toBe(true);
  });

  test('collision drop never removes a threshold in favour of a domain edge', () => {
    const nearEdgeThresholds: Thresholds = {
      bgLow: 42,
      bgTargetBottom: 80,
      bgTargetTop: 180,
      bgHigh: 398,
    };
    const ticks = buildYTicks(nearEdgeThresholds, 'mg/dL', 'en', 20, 200, 16);
    const values = ticks.map((t) => t.mgdl);

    expect(values).toContain(42);
    expect(values).toContain(398);
    expect(values).not.toContain(40);
    expect(values).not.toContain(400);
  });

  test.each([256, 320] as const)(
    'keeps all four default threshold tick labels without overlap at height %i px',
    (height) => {
      const layout = buildLayout({
        readings: [{ id: 'r1', at: START + 10 * MIN, mgdl: 120, type: 'sgv' }],
        treatments: [],
        start: START,
        end: END,
        unit: 'mg/dL',
        thresholds: DEFAULT_THRESHOLDS,
        width: 320,
        height,
        locale: 'en',
        rootFontSize: 16,
      });

      const values = layout.yTicks.map((t) => t.mgdl);
      expect(values).toContain(DEFAULT_THRESHOLDS.bgLow);
      expect(values).toContain(DEFAULT_THRESHOLDS.bgTargetBottom);
      expect(values).toContain(DEFAULT_THRESHOLDS.bgTargetTop);
      expect(values).toContain(DEFAULT_THRESHOLDS.bgHigh);

      const minGapPx = Math.max(12, 16 * 1.1);
      const byLabelY = [...layout.yTicks].sort((a, b) => a.labelY - b.labelY);
      for (let i = 1; i < byLabelY.length; i += 1) {
        const prev = byLabelY[i - 1];
        const curr = byLabelY[i];
        expect((curr?.labelY ?? 0) - (prev?.labelY ?? 0)).toBeGreaterThanOrEqual(minGapPx - 0.001);
      }
    },
  );

  test('keeps stacked high threshold labels (360 / 380) within minGapPx of their own lines at 256 px', () => {
    const thresholds: Thresholds = {
      bgLow: 55,
      bgTargetBottom: 80,
      bgTargetTop: 360,
      bgHigh: 380,
    };
    const layout = buildLayout({
      readings: [{ id: 'r1', at: START + 10 * MIN, mgdl: 120, type: 'sgv' }],
      treatments: [],
      start: START,
      end: END,
      unit: 'mg/dL',
      thresholds,
      width: 320,
      height: 256,
      locale: 'en',
      rootFontSize: 16,
    });

    const minGapPx = Math.max(12, 16 * 1.1);
    const byLabelY = [...layout.yTicks].sort((a, b) => a.labelY - b.labelY);
    for (let i = 1; i < byLabelY.length; i += 1) {
      const prev = byLabelY[i - 1];
      const curr = byLabelY[i];
      expect((curr?.labelY ?? 0) - (prev?.labelY ?? 0)).toBeGreaterThanOrEqual(minGapPx - 0.001);
    }

    for (const tick of layout.yTicks) {
      if (tick.isThreshold) {
        expect(Math.abs(tick.labelY - tick.y)).toBeLessThanOrEqual(minGapPx + 0.001);
      }
    }
    const values = layout.yTicks.map((t) => t.mgdl);
    expect(values).toContain(360);
    expect(values).toContain(380);
  });

  test('places the treatment marker lane outside [plotTop, plotTop + plotHeight]', () => {
    const layout = buildLayout({
      readings: [{ id: 'r1', at: START + 10 * MIN, mgdl: 120, type: 'sgv' }],
      treatments: [{ id: 't1', at: START + 20 * MIN, carbs: 30 }],
      start: START,
      end: END,
      unit: 'mg/dL',
      width: 320,
      height: 256,
      locale: 'en',
      rootFontSize: 16,
    });

    const outsidePlot =
      layout.treatmentLaneY < layout.plotTop ||
      layout.treatmentLaneY > layout.plotTop + layout.plotHeight;
    expect(outsidePlot).toBe(true);
    expect(layout.treatmentLaneY).toBeLessThan(256);
  });

  test('plots MBG below 40 as a clamped edge marker instead of a sensor error', () => {
    const layout = buildLayout({
      readings: [
        { id: 'mbg-30', at: START + 10 * MIN, mgdl: 30, type: 'mbg' },
        { id: 'mbg-120', at: START + 20 * MIN, mgdl: 120, type: 'mbg' },
        { id: 'mbg-450', at: START + 30 * MIN, mgdl: 450, type: 'mbg' },
        { id: 'mbg-null', at: START + 40 * MIN, mgdl: null, type: 'mbg' },
        { id: 'mbg-zero', at: START + 50 * MIN, mgdl: 0, type: 'mbg' },
      ],
      treatments: [],
      start: START,
      end: END,
      unit: 'mg/dL',
      width: 600,
      height: 300,
      locale: 'en',
    });

    expect(layout.mbgPoints).toHaveLength(3);
    expect(layout.mbgPoints[0]?.id).toBe('mbg-30');
    expect(layout.mbgPoints[0]?.edge).toBe('below');
    expect(layout.mbgPoints[0]?.y).toBe(computeY(Y_MIN, layout.plotTop, layout.plotHeight));
    expect(layout.mbgPoints[1]?.id).toBe('mbg-120');
    expect(layout.mbgPoints[1]?.edge).toBeNull();
    expect(layout.mbgPoints[2]?.id).toBe('mbg-450');
    expect(layout.mbgPoints[2]?.edge).toBe('above');
    expect(layout.mbgPoints[2]?.y).toBe(computeY(Y_MAX, layout.plotTop, layout.plotHeight));
  });

  test('aligns X ticks to local minute 0 or 30 for a non-round start and keeps steps monotonic', () => {
    const nonRoundStart = Date.parse('2026-12-21T08:13:00.000Z');
    const nonRoundEnd = nonRoundStart + 6 * HOUR;

    const ticks30 = buildXTicks(nonRoundStart, nonRoundEnd, 30, 'en', 48, 800);
    expect(ticks30.length).toBeGreaterThan(0);
    for (const tick of ticks30) {
      const m = new Date(tick.at).getMinutes();
      expect(m === 0 || m === 30).toBe(true);
    }
    for (let i = 1; i < ticks30.length; i += 1) {
      const current = ticks30[i];
      const previous = ticks30[i - 1];
      expect(current?.at).toBeGreaterThan(previous?.at ?? Number.NEGATIVE_INFINITY);
    }

    const ticks60 = buildXTicks(nonRoundStart, nonRoundEnd, 60, 'en', 48, 800);
    expect(ticks60.length).toBeGreaterThan(0);
    for (const tick of ticks60) {
      expect(new Date(tick.at).getMinutes()).toBe(0);
    }
  });

  test('chooses X tick step based on span and width', () => {
    const shortWide = chooseXTickStepMinutes(2 * HOUR, 800, 16);
    const longNarrow = chooseXTickStepMinutes(24 * HOUR, 260, 16);
    expect(longNarrow).toBeGreaterThan(shortWide);
  });

  test('marks the first tick after local midnight as a new day', () => {
    const localEvening = new Date(2026, 11, 21, 22, 0, 0, 0).getTime();
    const localMorning = new Date(2026, 11, 22, 4, 0, 0, 0).getTime();
    const ticks = buildXTicks(localEvening, localMorning, 60, 'en', 48, 800);
    const midnightTick = ticks.find((t) => new Date(t.at).getHours() === 0);

    expect(midnightTick?.isNewDay).toBe(true);
  });

  test('sorts unsorted input ascending, keeps duplicates, and treats end <= start as empty', () => {
    const readings: ChartReading[] = [
      { id: 'c', at: START + 20 * MIN, mgdl: 130, type: 'sgv' },
      { id: 'a1', at: START + 10 * MIN, mgdl: 100, type: 'sgv' },
      { id: 'a2', at: START + 10 * MIN, mgdl: 105, type: 'sgv' },
    ];

    const layout = buildLayout({
      readings,
      treatments: [],
      start: START,
      end: END,
      unit: 'mg/dL',
      width: 600,
      height: 300,
      locale: 'en',
    });

    expect(layout.sgvPoints.map((p) => p.id)).toEqual(['a1', 'a2', 'c']);
    expect(layout.sgvPoints[2]?.isLast).toBe(true);

    expect(isChartEmpty(readings, [], START, START)).toBe(true);
    expect(isChartEmpty(readings, [], END, START)).toBe(true);
  });

  test('empty rules: no readings and no treatments is empty; errors/null only is not empty', () => {
    expect(isChartEmpty([], [], START, END)).toBe(true);
    expect(
      isChartEmpty(
        [
          { id: 'e1', at: START + 10 * MIN, mgdl: 12, type: 'sgv' },
          { id: 'n1', at: START + 20 * MIN, mgdl: null, type: 'sgv' },
        ],
        [],
        START,
        END,
      ),
    ).toBe(false);
  });

  test('emits markers for carbs, insulin and notes and ignores empty treatments', () => {
    const treatments: ChartTreatment[] = [
      { id: 'combo', at: START + 30 * MIN, carbs: 45, insulin: 3.5, notes: 'Lunch' },
      { id: 'empty', at: START + 60 * MIN },
      { id: 'blank-note', at: START + 70 * MIN, notes: '   ' },
    ];

    const layout = buildLayout({
      readings: [],
      treatments,
      start: START,
      end: END,
      unit: 'mg/dL',
      width: 600,
      height: 300,
      locale: 'en',
    });

    expect(layout.isEmpty).toBe(false);
    expect(layout.treatmentMarkers.map((m) => m.kind)).toEqual(['carbs', 'insulin', 'note']);
  });
});
