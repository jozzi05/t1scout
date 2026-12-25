import './uplot.css';

import type uPlot from 'uplot';
import { afterEach, describe, expect, test, vi } from 'vitest';
import { page, userEvent } from 'vitest/browser';

import type { TimeWindow, WindowBounds } from '../Chart/timeWindow';
import { createRangeSlider, type RangeSlider } from './rangeSlider';

const TEST_ID = 'slider-host';
/** 400 px over 4000 ms: 10 ms per pixel. */
const WIDTH = 400;
const bounds: WindowBounds = { loaded: { start: 0, end: 4000 }, minSpan: 100 };

const options: uPlot.Options = {
  width: WIDTH,
  height: 44,
  ms: 1,
  legend: { show: false },
  cursor: { show: false, drag: { x: false, y: false, setScale: false } },
  select: { show: true, over: true, left: 0, top: 0, width: 0, height: 0 },
  padding: [0, 0, 0, 0],
  scales: { x: { time: true, min: 0, max: 4000 }, y: { range: () => [0, 10] } },
  axes: [{ show: false }, { show: false }],
  series: [{}, { stroke: 'transparent' }],
};

let slider: RangeSlider | null = null;

afterEach(() => {
  slider?.destroy();
  slider = null;
  document.body.replaceChildren();
});

/** A slider showing `initial` (1000–2000 ms); `set` applies a window and syncs it back, as the plot's scale hook does. */
async function setup(initial: TimeWindow = { start: 1000, end: 2000 }) {
  const host = document.createElement('div');
  host.dataset.testid = TEST_ID;
  document.body.append(host);
  let shown = initial;
  const onEnd = vi.fn();
  const created = createRangeSlider(
    host,
    options,
    [
      [0, 4000],
      [5, 5],
    ],
    {
      get: () => shown,
      set: (window) => {
        shown = window;
        created.sync(window);
      },
      bounds: () => bounds,
      onEnd,
    },
  );
  slider = created;
  const windowBox = page.getByTestId('glucose-chart-slider-window');
  const width = (initial.end - initial.start) / 10;
  await expect.poll(() => windowBox.element().getBoundingClientRect().width).toBeCloseTo(width, 0);
  return { host: page.getByTestId(TEST_ID), windowBox, onEnd, shown: () => shown };
}

// Drags end on the host (in its coordinates): the dragged window moves under the pointer, so Playwright
// could never settle on it as the drop target.
describe('createRangeSlider', () => {
  test('places the window box over the visible window', async () => {
    const { host, windowBox } = await setup();
    const hostBox = host.element().getBoundingClientRect();
    const box = windowBox.element().getBoundingClientRect();
    expect(box.left - hostBox.left).toBeCloseTo(100, 0);
    expect(box.width).toBeCloseTo(100, 0);
  });

  test('dragging the window moves it and keeps its span', async () => {
    const { host, windowBox, onEnd, shown } = await setup();
    await userEvent.dragAndDrop(windowBox, host, {
      sourcePosition: { x: 50, y: 20 },
      targetPosition: { x: 250, y: 20 },
    });
    await vi.waitFor(() => {
      expect(onEnd).toHaveBeenCalledOnce();
    });
    expect(shown().start).toBeCloseTo(2000, -2);
    expect(shown().end - shown().start).toBeCloseTo(1000);
    expect(onEnd).toHaveBeenCalledWith(shown());
  });

  test('dragging the end grip resizes the window and keeps its start', async () => {
    const { host, onEnd, shown } = await setup();
    const grip = page.getByTestId('glucose-chart-slider-end');
    await userEvent.dragAndDrop(grip, host, {
      sourcePosition: { x: 12, y: 20 },
      targetPosition: { x: 258, y: 20 },
    });
    await vi.waitFor(() => {
      expect(onEnd).toHaveBeenCalledOnce();
    });
    expect(shown().start).toBe(1000);
    expect(shown().end).toBeCloseTo(2500, -2);
  });

  test('dragging the start grip past the end stops at the minimum span', async () => {
    const { host, onEnd, shown } = await setup();
    const grip = page.getByTestId('glucose-chart-slider-start');
    await userEvent.dragAndDrop(grip, host, {
      sourcePosition: { x: 12, y: 20 },
      targetPosition: { x: 292, y: 20 },
    });
    await vi.waitFor(() => {
      expect(onEnd).toHaveBeenCalledOnce();
    });
    expect(shown()).toEqual({ start: 1900, end: 2000 });
  });

  test('a press on a grip of a window too narrow to resize moves the window', async () => {
    // 10 px wide: its grips cover it, so a press there moves it instead of resizing it.
    const { host, onEnd, shown } = await setup({ start: 1500, end: 1600 });
    await userEvent.dragAndDrop(host, host, {
      sourcePosition: { x: 155, y: 20 },
      targetPosition: { x: 255, y: 20 },
    });
    await vi.waitFor(() => {
      expect(onEnd).toHaveBeenCalledOnce();
    });
    expect(shown().start).toBeCloseTo(2500, -2);
    expect(shown().end - shown().start).toBeCloseTo(100);
  });

  test('a press outside the window centres it there, inside the loaded range', async () => {
    const { host, onEnd, shown } = await setup();
    await userEvent.click(host, { position: { x: 350, y: 20 } });
    await vi.waitFor(() => {
      expect(onEnd).toHaveBeenCalledOnce();
    });
    expect(shown()).toEqual({ start: 3000, end: 4000 });
  });

  test('destroying the slider mid-drag ends the drag once, where it got to', async () => {
    const { windowBox, onEnd, shown } = await setup();
    const box = windowBox.element().getBoundingClientRect();
    const at = (x: number, type: string) =>
      new PointerEvent(type, {
        pointerId: 9,
        clientX: x,
        clientY: box.top + box.height / 2,
        bubbles: true,
        cancelable: true,
      });
    const middle = box.left + box.width / 2;
    windowBox.element().dispatchEvent(at(middle, 'pointerdown'));
    windowBox.element().dispatchEvent(at(middle + 50, 'pointermove'));
    slider?.destroy();
    slider = null;
    expect(onEnd).toHaveBeenCalledExactlyOnceWith(shown());
    expect(shown().start).toBeCloseTo(1500, -1);
    expect(shown().end - shown().start).toBeCloseTo(1000);
  });
});
