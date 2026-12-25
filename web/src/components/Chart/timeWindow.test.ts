import { describe, expect, test } from 'vitest';

import {
  clampWindow,
  dragWindow,
  panBy,
  pinchWindow,
  sameWindow,
  zoomAround,
  type WindowBounds,
} from './timeWindow';

const bounds: WindowBounds = { loaded: { start: 0, end: 1000 }, minSpan: 100 };

describe('timeWindow', () => {
  test('sameWindow compares both edges', () => {
    expect(sameWindow({ start: 1, end: 2 }, { start: 1, end: 2 })).toBe(true);
    expect(sameWindow({ start: 1, end: 2 }, { start: 1, end: 3 })).toBe(false);
  });

  test('clampWindow keeps a window inside the loaded range and at least the minimum span', () => {
    expect(clampWindow({ start: -50, end: 150 }, bounds)).toEqual({ start: 0, end: 200 });
    expect(clampWindow({ start: 950, end: 1150 }, bounds)).toEqual({ start: 800, end: 1000 });
    expect(clampWindow({ start: 500, end: 520 }, bounds)).toEqual({ start: 460, end: 560 });
    expect(clampWindow({ start: 500, end: 520 }, bounds, 0)).toEqual({ start: 500, end: 600 });
    expect(clampWindow({ start: -500, end: 2000 }, bounds)).toEqual({ start: 0, end: 1000 });
  });

  test('clampWindow shows the whole range when it is shorter than the minimum span', () => {
    const short = { loaded: { start: 0, end: 50 }, minSpan: 100 };
    expect(clampWindow({ start: 10, end: 20 }, short)).toEqual({ start: 0, end: 50 });
  });

  test('zoomAround keeps the time under the cursor in place', () => {
    const zoomed = zoomAround({ start: 200, end: 600 }, 0.25, 0.5, bounds);
    expect(zoomed).toEqual({ start: 250, end: 450 });
    const anchorBefore = 200 + 0.25 * 400;
    expect(zoomed.start + 0.25 * (zoomed.end - zoomed.start)).toBe(anchorBefore);
  });

  test('zoomAround stops at the minimum span and the loaded range', () => {
    expect(zoomAround({ start: 400, end: 600 }, 0.5, 0.1, bounds)).toEqual({
      start: 450,
      end: 550,
    });
    expect(zoomAround({ start: 400, end: 600 }, 0.5, 10, bounds)).toEqual({ start: 0, end: 1000 });
  });

  test('panBy moves by a share of the span and stops at the loaded edges', () => {
    expect(panBy({ start: 200, end: 400 }, 0.5, bounds)).toEqual({ start: 300, end: 500 });
    expect(panBy({ start: 200, end: 400 }, -2, bounds)).toEqual({ start: 0, end: 200 });
    expect(panBy({ start: 700, end: 900 }, 1, bounds)).toEqual({ start: 800, end: 1000 });
  });

  test('pinchWindow zooms from the window at the start of the pinch, so steps never drift', () => {
    const start = { start: 200, end: 600 };
    expect(pinchWindow(start, 0.5, 0.5, 2, bounds)).toEqual({ start: 300, end: 500 });
    expect(pinchWindow(start, 0.5, 0.5, 1, bounds)).toEqual(start);
    // The fingers moved left by a quarter of the plot without spreading: the window pans later.
    expect(pinchWindow(start, 0.5, 0.25, 1, bounds)).toEqual({ start: 300, end: 700 });
  });

  test('dragWindow on a grip moves one edge and keeps the minimum span', () => {
    const from = { start: 200, end: 600 };
    expect(dragWindow(from, 'start', -100, bounds)).toEqual({ start: 100, end: 600 });
    expect(dragWindow(from, 'start', 1000, bounds)).toEqual({ start: 500, end: 600 });
    expect(dragWindow(from, 'start', -1000, bounds)).toEqual({ start: 0, end: 600 });
    expect(dragWindow(from, 'end', 100, bounds)).toEqual({ start: 200, end: 700 });
    expect(dragWindow(from, 'end', -1000, bounds)).toEqual({ start: 200, end: 300 });
    expect(dragWindow(from, 'end', 1000, bounds)).toEqual({ start: 200, end: 1000 });
  });

  test('dragWindow on the window body moves it with its span inside the loaded range', () => {
    const from = { start: 200, end: 600 };
    expect(dragWindow(from, 'move', 100, bounds)).toEqual({ start: 300, end: 700 });
    expect(dragWindow(from, 'move', 1000, bounds)).toEqual({ start: 600, end: 1000 });
    expect(dragWindow(from, 'move', -1000, bounds)).toEqual({ start: 0, end: 400 });
  });
});
