import { beforeEach, expect, onTestFinished, test, vi } from 'vitest';
import { renderHook } from 'vitest-browser-react';

import { colorSchemeKey, useColorScheme } from './colorScheme';

beforeEach(() => {
  onTestFinished(() => {
    vi.restoreAllMocks();
    localStorage.removeItem(colorSchemeKey);
    delete document.documentElement.dataset.colorScheme;
  });
});

function loadStartupScript() {
  const script = document.createElement('script');
  onTestFinished(() => {
    script.remove();
  });
  return new Promise<void>((resolve, reject) => {
    script.onload = () => {
      resolve();
    };
    script.onerror = () => {
      reject(new Error('Could not load color-scheme.js'));
    };
    script.src = '/color-scheme.js';
    document.head.append(script);
  });
}

test('empty storage follows the system without forcing a scheme', async () => {
  const { result } = await renderHook(useColorScheme);
  expect(result.current[0]).toBe('system');
  expect(document.documentElement.dataset.colorScheme).toBeUndefined();
});

test('dark is stored and applied; system removes both overrides', async () => {
  const { result, act } = await renderHook(useColorScheme);
  await act(() => {
    result.current[1]('dark');
  });
  expect(result.current[0]).toBe('dark');
  expect(localStorage.getItem(colorSchemeKey)).toBe('dark');
  expect(document.documentElement.dataset.colorScheme).toBe('dark');
  await act(() => {
    result.current[1]('system');
  });
  expect(result.current[0]).toBe('system');
  expect(localStorage.getItem(colorSchemeKey)).toBeNull();
  expect(document.documentElement.dataset.colorScheme).toBeUndefined();
});

test('unrecognised storage values fall back to system', async () => {
  localStorage.setItem(colorSchemeKey, 'purple');
  const { result } = await renderHook(useColorScheme);
  expect(result.current[0]).toBe('system');
});

test('blocked storage keeps user choices in memory', async () => {
  function blocked(): never {
    throw new DOMException('Blocked', 'SecurityError');
  }
  vi.spyOn(Storage.prototype, 'getItem').mockImplementation(blocked);
  vi.spyOn(Storage.prototype, 'setItem').mockImplementation(blocked);
  const { result, act } = await renderHook(useColorScheme);
  expect(result.current[0]).toBe('system');
  await act(() => {
    result.current[1]('dark');
  });
  expect(result.current[0]).toBe('dark');
  expect(document.documentElement.dataset.colorScheme).toBe('dark');
  await act(() => {
    result.current[1]('system');
  });
});

test('another tab changing or clearing storage updates the hook and document', async () => {
  const { result, act } = await renderHook(useColorScheme);
  await act(() => {
    localStorage.setItem(colorSchemeKey, 'light');
    window.dispatchEvent(new StorageEvent('storage', { key: colorSchemeKey, newValue: 'light' }));
  });
  expect(result.current[0]).toBe('light');
  expect(document.documentElement.dataset.colorScheme).toBe('light');
  await act(() => {
    localStorage.removeItem(colorSchemeKey);
    window.dispatchEvent(new StorageEvent('storage', { key: null }));
  });
  expect(result.current[0]).toBe('system');
  expect(document.documentElement.dataset.colorScheme).toBeUndefined();
});

test('the startup script reads the preference written by the hook', async () => {
  const { result, act } = await renderHook(useColorScheme);
  await act(() => {
    result.current[1]('dark');
  });
  delete document.documentElement.dataset.colorScheme;
  await loadStartupScript();
  expect(document.documentElement.dataset.colorScheme).toBe('dark');
});

test('the startup script never copies an invalid preference into the document', async () => {
  localStorage.setItem(colorSchemeKey, 'purple');
  await loadStartupScript();
  expect(document.documentElement.dataset.colorScheme).toBeUndefined();
});
