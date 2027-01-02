import { type ReactNode } from 'react';
import { describe, expect, onTestFinished, test, vi } from 'vitest';
import { renderHook } from 'vitest-browser-react';

import { HEALTH_TIMEOUT_MS } from '../api/health';
import { createQueryClient } from '../api/queryClient';
import { createI18n } from '../i18n';
import { createMockApiClient } from '../test/api';
import { AppProviders } from './AppProviders';
import {
  SERVER_CHECK_INTERVAL_MS,
  SERVER_RECHECK_INTERVAL_MS,
  useServerStatus,
} from './useServerStatus';

/** Fake timers for TanStack's interval, retry and notify timers; real ones again after the test. */
function useFakeTimers() {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval'] });
  onTestFinished(() => {
    vi.useRealTimers();
  });
}

function wrapperWith(respond: (request: Request) => Response | Promise<Response>) {
  let calls = 0;
  const apiClient = createMockApiClient({
    '/healthz': {
      get: (request) => {
        calls += 1;
        return respond(request);
      },
    },
  });
  const i18n = createI18n('en');
  const queryClient = createQueryClient({ retryDelay: 0 });
  function Wrapper({ children }: { children: ReactNode }) {
    return (
      <AppProviders i18n={i18n} apiClient={apiClient} queryClient={queryClient}>
        {children}
      </AppProviders>
    );
  }
  return { Wrapper, calls: () => calls };
}

const okResponse = () => Response.json({ status: 'ok' });

/** A server that is switched off: no answer and no error until the request itself is aborted. */
const neverAnswers = (request: Request) =>
  new Promise<Response>((_resolve, reject) => {
    request.signal.addEventListener('abort', () => {
      reject(request.signal.reason as Error);
    });
  });

/** `AbortSignal.timeout` ignores fake timers, so the test itself decides when the time limit passes. */
function stubTimeLimit() {
  let current = new AbortController();
  const spy = vi.spyOn(AbortSignal, 'timeout').mockImplementation(() => {
    current = new AbortController();
    return current.signal;
  });
  onTestFinished(() => {
    spy.mockRestore();
  });
  return {
    spy,
    pass: () => {
      current.abort(new DOMException('Timed out', 'TimeoutError'));
    },
  };
}

describe('useServerStatus', () => {
  test('rechecks on its own while failing and is reachable again once the server answers', async () => {
    useFakeTimers();
    let respond: () => Response | Promise<Response> = () =>
      Promise.reject(new TypeError('Failed to fetch'));
    const { Wrapper } = wrapperWith(() => respond());
    const { result } = await renderHook(() => useServerStatus(), { wrapper: Wrapper });

    await vi.advanceTimersByTimeAsync(100);
    expect(result.current.reachable).toBe(false);
    expect(result.current.lastAnsweredAt).toBeUndefined();

    respond = okResponse;
    await vi.advanceTimersByTimeAsync(SERVER_RECHECK_INTERVAL_MS);

    // The answer's body is read in real time, which the fake clock doesn't wait for.
    await vi.waitFor(() => {
      expect(result.current.reachable).toBe(true);
    });
    expect(result.current.lastAnsweredAt).toBeInstanceOf(Date);
  });

  test('a server that never answers is unreachable after the time limit, and recovers on its own', async () => {
    useFakeTimers();
    const limit = stubTimeLimit();
    let respond: (request: Request) => Response | Promise<Response> = neverAnswers;
    const { Wrapper, calls } = wrapperWith((request) => respond(request));
    const { result } = await renderHook(() => useServerStatus(), { wrapper: Wrapper });

    await vi.advanceTimersByTimeAsync(100);
    expect(limit.spy).toHaveBeenLastCalledWith(HEALTH_TIMEOUT_MS);
    limit.pass();
    await vi.advanceTimersByTimeAsync(100);
    expect(calls()).toBe(2);
    expect(result.current.reachable).toBe(true);
    limit.pass();
    await vi.advanceTimersByTimeAsync(100);
    expect(result.current.reachable).toBe(false);

    respond = okResponse;
    await vi.advanceTimersByTimeAsync(SERVER_RECHECK_INTERVAL_MS);

    // The answer's body is read in real time, which the fake clock doesn't wait for.
    await vi.waitFor(() => {
      expect(result.current.reachable).toBe(true);
    });
  });

  test('stays unreachable while a recheck is running, when the server has never answered', async () => {
    useFakeTimers();
    const limit = stubTimeLimit();
    let respond: (request: Request) => Response | Promise<Response> = () =>
      Promise.reject(new TypeError('Failed to fetch'));
    const { Wrapper, calls } = wrapperWith((request) => respond(request));
    const { result } = await renderHook(() => useServerStatus(), { wrapper: Wrapper });

    await vi.advanceTimersByTimeAsync(100);
    expect(calls()).toBe(2);
    expect(result.current.reachable).toBe(false);

    respond = neverAnswers;
    await vi.advanceTimersByTimeAsync(SERVER_RECHECK_INTERVAL_MS);
    expect(calls()).toBe(3);
    expect(result.current.reachable).toBe(false);

    limit.pass();
    await vi.advanceTimersByTimeAsync(100);
    expect(calls()).toBe(4);
    expect(result.current.reachable).toBe(false);

    limit.pass();
    await vi.advanceTimersByTimeAsync(100);
    expect(result.current.reachable).toBe(false);
    expect(result.current.lastAnsweredAt).toBeUndefined();
  });

  test('checks the server again every interval while it answers', async () => {
    useFakeTimers();
    const { Wrapper, calls } = wrapperWith(okResponse);
    const { result } = await renderHook(() => useServerStatus(), { wrapper: Wrapper });

    await vi.advanceTimersByTimeAsync(100);
    expect(result.current.reachable).toBe(true);
    expect(calls()).toBe(1);

    await vi.advanceTimersByTimeAsync(SERVER_CHECK_INTERVAL_MS);

    expect(calls()).toBe(2);
    expect(result.current.reachable).toBe(true);
  });
});
