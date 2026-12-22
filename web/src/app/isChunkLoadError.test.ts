import { describe, expect, test } from 'vitest';

import { isChunkLoadError } from './isChunkLoadError';

describe('isChunkLoadError', () => {
  test('returns true for Chromium dynamic-import failure', () => {
    expect(
      isChunkLoadError(
        new TypeError(
          'Failed to fetch dynamically imported module: https://example.test/assets/chunk.js',
        ),
      ),
    ).toBe(true);
  });

  test('returns true for Firefox dynamic-import failure', () => {
    expect(
      isChunkLoadError(
        new TypeError(
          'error loading dynamically imported module: https://example.test/assets/chunk.js',
        ),
      ),
    ).toBe(true);
  });

  test('returns true for WebKit dynamic-import failure', () => {
    expect(isChunkLoadError(new TypeError('Importing a module script failed.'))).toBe(true);
  });

  test('returns true for Vite CSS preload failure prefix', () => {
    expect(
      isChunkLoadError(new Error('Unable to preload CSS for /assets/SettingsPage-abc123.css')),
    ).toBe(true);
  });

  test('returns false for generic Error', () => {
    expect(isChunkLoadError(new Error('render failed'))).toBe(false);
  });

  test('returns false for non-Error values', () => {
    expect(isChunkLoadError('Failed to fetch dynamically imported module')).toBe(false);
    expect(isChunkLoadError(null)).toBe(false);
  });
});
