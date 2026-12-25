import { afterEach, describe, expect, test, vi } from 'vitest';
import { page, userEvent } from 'vitest/browser';

import type { TimeWindow, WindowBounds } from '../Chart/timeWindow';
import { attachGestures, capturePointer } from './gestures';

const TEST_ID = 'gesture-surface';
const WIDTH = 400;
const bounds: WindowBounds = { loaded: { start: 0, end: 4000 }, minSpan: 100 };

let detach: () => void = () => undefined;

afterEach(() => {
  detach();
  document.body.replaceChildren();
});

/** A plot-sized surface (a canvas sizes itself from its attributes) with gestures on a 1000 ms window. */
function setup(options?: { wheelNeedsModifier?: boolean }) {
  const surface = document.createElement('canvas');
  surface.width = WIDTH;
  surface.height = 100;
  surface.dataset.testid = TEST_ID;
  document.body.append(surface);
  let shown: TimeWindow = { start: 2000, end: 3000 };
  const set = vi.fn((window: TimeWindow) => {
    shown = window;
  });
  const onStart = vi.fn();
  const onEnd = vi.fn();
  detach = attachGestures(
    surface,
    { get: () => shown, set, bounds: () => bounds, onStart, onEnd },
    options,
  );
  return { surface, locator: page.getByTestId(TEST_ID), set, onStart, onEnd, shown: () => shown };
}

function pointer(type: string, id: number, x: number, surface: HTMLElement): PointerEvent {
  const box = surface.getBoundingClientRect();
  return new PointerEvent(type, {
    pointerId: id,
    pointerType: 'touch',
    clientX: box.left + x,
    clientY: box.top + 50,
    bubbles: true,
    cancelable: true,
  });
}

function nextFrame(): Promise<void> {
  return new Promise((resolve) => {
    requestAnimationFrame(() => {
      resolve();
    });
  });
}

describe('attachGestures', () => {
  test('a mouse drag pans the window by the dragged share and ends once', async () => {
    const { locator, onStart, onEnd, shown } = setup();
    await userEvent.dragAndDrop(locator, locator, {
      sourcePosition: { x: 300, y: 50 },
      targetPosition: { x: 100, y: 50 },
    });
    // Dragged left by half the plot: half a span later.
    await vi.waitFor(() => {
      expect(onEnd).toHaveBeenCalledOnce();
    });
    expect(onStart).toHaveBeenCalledOnce();
    expect(shown().start).toBeCloseTo(2500, -1);
    expect(shown().end - shown().start).toBeCloseTo(1000);
    expect(onEnd).toHaveBeenCalledWith(shown());
  });

  test('a click under the drag threshold changes nothing', async () => {
    const { locator, set, onEnd } = setup();
    await userEvent.click(locator);
    expect(set).not.toHaveBeenCalled();
    expect(onEnd).not.toHaveBeenCalled();
  });

  test('a plain wheel is left to the page; Ctrl + wheel zooms around the cursor', async () => {
    const { surface, locator, onEnd, shown } = setup();
    const plain = new WheelEvent('wheel', { deltaY: -100, bubbles: true, cancelable: true });
    surface.dispatchEvent(plain);
    expect(plain.defaultPrevented).toBe(false);
    await userEvent.keyboard('{Control>}');
    await userEvent.wheel(locator, { direction: 'up', times: 2 });
    await userEvent.keyboard('{/Control}');
    await vi.waitFor(() => {
      expect(onEnd).toHaveBeenCalledOnce();
    });
    expect(shown().end - shown().start).toBeLessThan(1000);
  });

  test('the wheel zooms without a modifier when the setting says so', async () => {
    const { surface } = setup({ wheelNeedsModifier: false });
    const plain = new WheelEvent('wheel', { deltaY: -100, bubbles: true, cancelable: true });
    surface.dispatchEvent(plain);
    expect(plain.defaultPrevented).toBe(true);
    await nextFrame();
  });

  test('two fingers spreading zoom in around their midpoint', async () => {
    const { surface, onEnd, shown } = setup();
    surface.dispatchEvent(pointer('pointerdown', 1, 150, surface));
    surface.dispatchEvent(pointer('pointerdown', 2, 250, surface));
    surface.dispatchEvent(pointer('pointermove', 1, 100, surface));
    surface.dispatchEvent(pointer('pointermove', 2, 300, surface));
    await nextFrame();
    surface.dispatchEvent(pointer('pointerup', 1, 100, surface));
    surface.dispatchEvent(pointer('pointerup', 2, 300, surface));
    expect(shown()).toEqual({ start: 2250, end: 2750 });
    expect(onEnd).toHaveBeenCalledOnce();
  });

  test('pointer moves within one frame apply once, and pointercancel ends the drag once', async () => {
    const { surface, set, onEnd, shown } = setup();
    surface.dispatchEvent(pointer('pointerdown', 7, 300, surface));
    surface.dispatchEvent(pointer('pointermove', 7, 250, surface));
    surface.dispatchEvent(pointer('pointermove', 7, 200, surface));
    surface.dispatchEvent(pointer('pointermove', 7, 100, surface));
    expect(set).not.toHaveBeenCalled();
    await nextFrame();
    expect(set).toHaveBeenCalledOnce();
    surface.dispatchEvent(pointer('pointercancel', 7, 100, surface));
    surface.dispatchEvent(pointer('pointerup', 7, 100, surface));
    expect(onEnd).toHaveBeenCalledExactlyOnceWith(shown());
    expect(shown()).toEqual({ start: 2500, end: 3500 });
  });

  test('after detaching, input no longer moves the window', async () => {
    const { surface, set } = setup();
    detach();
    surface.dispatchEvent(pointer('pointerdown', 3, 300, surface));
    surface.dispatchEvent(pointer('pointermove', 3, 100, surface));
    surface.dispatchEvent(new WheelEvent('wheel', { deltaY: -100, ctrlKey: true }));
    await nextFrame();
    expect(set).not.toHaveBeenCalled();
  });

  test('detaching mid-drag ends the drag once, where it got to', () => {
    const { surface, onEnd, shown } = setup();
    surface.dispatchEvent(pointer('pointerdown', 4, 300, surface));
    surface.dispatchEvent(pointer('pointermove', 4, 100, surface));
    detach();
    detach();
    expect(onEnd).toHaveBeenCalledExactlyOnceWith(shown());
    expect(shown()).toEqual({ start: 2500, end: 3500 });
  });

  test('detaching mid-wheel-zoom ends the zoom once, and its end timer no longer fires', async () => {
    const { surface, onEnd, shown } = setup();
    surface.dispatchEvent(
      new WheelEvent('wheel', { deltaY: -100, ctrlKey: true, bubbles: true, cancelable: true }),
    );
    detach();
    expect(onEnd).toHaveBeenCalledExactlyOnceWith(shown());
    expect(shown().end - shown().start).toBeLessThan(1000);
    await new Promise((resolve) => setTimeout(resolve, 400));
    expect(onEnd).toHaveBeenCalledOnce();
  });

  test('capturePointer ignores a pointer that is no longer active', () => {
    const { surface } = setup();
    expect(() => {
      capturePointer(surface, 12345);
    }).not.toThrow();
  });
});
