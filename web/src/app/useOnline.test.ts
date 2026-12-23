import { renderHook } from 'vitest-browser-react';
import { afterEach, describe, expect, test, vi } from 'vitest';

import { useOnline } from './useOnline';

function stubOnline(value: boolean) {
  return vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(value);
}

describe('useOnline', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  test('reads initial snapshot as true when navigator.onLine is true', async () => {
    stubOnline(true);
    const { result } = await renderHook(() => useOnline());
    expect(result.current).toBe(true);
  });

  test('reads initial snapshot as false when navigator.onLine is false', async () => {
    stubOnline(false);
    const { result } = await renderHook(() => useOnline());
    expect(result.current).toBe(false);
  });

  test('follows offline and online window events', async () => {
    const spy = stubOnline(true);
    const { result, act } = await renderHook(() => useOnline());
    expect(result.current).toBe(true);

    await act(() => {
      spy.mockReturnValue(false);
      window.dispatchEvent(new Event('offline'));
    });
    expect(result.current).toBe(false);

    await act(() => {
      spy.mockReturnValue(true);
      window.dispatchEvent(new Event('online'));
    });
    expect(result.current).toBe(true);
  });

  test('unsubscribes from window events on unmount', async () => {
    const addSpy = vi.spyOn(window, 'addEventListener');
    const removeSpy = vi.spyOn(window, 'removeEventListener');
    const { unmount } = await renderHook(() => useOnline());

    const onlineListener = addSpy.mock.calls.find(([type]) => type === 'online')?.[1];
    const offlineListener = addSpy.mock.calls.find(([type]) => type === 'offline')?.[1];
    expect(onlineListener).toBeDefined();
    expect(offlineListener).toBeDefined();

    await unmount();

    expect(removeSpy).toHaveBeenCalledWith('online', onlineListener);
    expect(removeSpy).toHaveBeenCalledWith('offline', offlineListener);
  });
});
