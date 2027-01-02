import { expect, inject, onTestFinished, test, vi } from 'vitest';
import { page } from 'vitest/browser';

import { screenshot } from './render';

// `mise run test:web` and CI run with screenshots off (vitest.config.ts `provide`), so this runs there.
test.skipIf(inject('screenshots'))(
  'screenshot() takes no picture and leaves the window alone when screenshots are off',
  async () => {
    // Taller than the window, so screenshot() would grow the viewport if it ran.
    const tall = document.createElement('div');
    tall.append(...Array.from({ length: 200 }, () => document.createElement('br')));
    document.body.append(tall);
    expect(document.documentElement.scrollHeight).toBeGreaterThan(window.innerHeight);
    const takePicture = vi.spyOn(page, 'screenshot');
    const resize = vi.spyOn(page, 'viewport');
    onTestFinished(() => {
      tall.remove();
      vi.restoreAllMocks();
    });

    await screenshot();

    expect(takePicture).not.toHaveBeenCalled();
    expect(resize).not.toHaveBeenCalled();
  },
);
