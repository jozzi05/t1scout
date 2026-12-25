import { describe, expect, test, vi } from 'vitest';

import type { TimeWindow } from '../Chart/timeWindow';
import { animateWindow } from './animateWindow';

const from = { start: 0, end: 1000 };
const to = { start: 500, end: 700 };

function nextFrame(): Promise<void> {
  return new Promise((resolve) => {
    requestAnimationFrame(() => {
      resolve();
    });
  });
}

describe('animateWindow', () => {
  test('eases over several frames and ends exactly on the target', async () => {
    const applied: TimeWindow[] = [];
    const done = vi.fn();
    animateWindow(
      from,
      to,
      (window) => {
        applied.push(window);
      },
      {
        reducedMotion: false,
        ms: 60,
        onDone: done,
      },
    );
    await vi.waitFor(() => {
      expect(done).toHaveBeenCalledOnce();
    });
    expect(applied.length).toBeGreaterThan(1);
    expect(applied.at(-1)).toEqual(to);
    expect(applied[0]?.start).toBeLessThan(to.start);
  });

  test('applies the target at once under reduced motion', () => {
    const apply = vi.fn();
    animateWindow(from, to, apply, { reducedMotion: true });
    expect(apply).toHaveBeenCalledExactlyOnceWith(to);
  });

  test('cancel stops it before the target', async () => {
    const apply = vi.fn();
    const done = vi.fn();
    const cancel = animateWindow(from, to, apply, {
      reducedMotion: false,
      ms: 10_000,
      onDone: done,
    });
    await nextFrame();
    await nextFrame();
    cancel();
    const calls = apply.mock.calls.length;
    await nextFrame();
    await nextFrame();
    expect(apply).toHaveBeenCalledTimes(calls);
    expect(apply).not.toHaveBeenCalledWith(to);
    expect(done).not.toHaveBeenCalled();
  });
});
