import { type ReactNode } from 'react';
import { describe, expect, test } from 'vitest';
import { renderHook } from 'vitest-browser-react';

import { AppProviders } from '../app/AppProviders';
import { createI18n } from '../i18n';
import { createMockApiClient } from '../test/api';
import type { ApiClient } from './client';
import { ApiError, apiErrorKey } from './errors';
import { useHealthQuery } from './health';
import { createQueryClient } from './queryClient';

function createWrapper(apiClient: ApiClient, queryClient = createQueryClient({ retry: false })) {
  const i18n = createI18n('en');
  return function Wrapper({ children }: { children: ReactNode }) {
    return (
      <AppProviders i18n={i18n} apiClient={apiClient} queryClient={queryClient}>
        {children}
      </AppProviders>
    );
  };
}

describe('useHealthQuery', () => {
  test('returns health response on 200', async () => {
    const apiClient = createMockApiClient({
      '/healthz': {
        get: () => ({ status: 200, body: { status: 'ok' } }),
      },
    });

    const { result } = await renderHook(() => useHealthQuery(), {
      wrapper: createWrapper(apiClient),
    });

    await expect.poll(() => result.current.isSuccess).toBe(true);
    expect(result.current.data).toEqual({ status: 'ok' });
  });

  test('rejects with ApiError(503) mapped to server error key', async () => {
    const apiClient = createMockApiClient({
      '/healthz': {
        get: () => ({ status: 503, body: { status: 'unavailable' } }),
      },
    });

    const { result } = await renderHook(() => useHealthQuery(), {
      wrapper: createWrapper(apiClient),
    });

    await expect.poll(() => result.current.isError).toBe(true);
    expect(result.current.error).toBeInstanceOf(ApiError);
    expect(result.current.error).toEqual(expect.objectContaining({ status: 503 }));
    expect(apiErrorKey(result.current.error)).toBe('api.error.server');
  });

  test('maps fetch rejection to network error key', async () => {
    const apiClient = createMockApiClient({
      '/healthz': {
        get: () => Promise.reject(new TypeError('Failed to fetch')),
      },
    });

    const { result } = await renderHook(() => useHealthQuery(), {
      wrapper: createWrapper(apiClient),
    });

    await expect.poll(() => result.current.isError).toBe(true);
    expect(apiErrorKey(result.current.error)).toBe('api.error.network');
  });

  test('does not retry 4xx responses with the default query client policy', async () => {
    let calls = 0;
    const apiClient = createMockApiClient({
      '/healthz': {
        get: () => {
          calls += 1;
          return new Response(null, { status: 404 });
        },
      },
    });

    const { result } = await renderHook(() => useHealthQuery(), {
      wrapper: createWrapper(apiClient, createQueryClient({ retryDelay: 0 })),
    });

    await expect.poll(() => result.current.isError).toBe(true);
    expect(calls).toBe(1);
  });

  test('retries 5xx responses once with the default query client policy', async () => {
    let calls = 0;
    const apiClient = createMockApiClient({
      '/healthz': {
        get: () => {
          calls += 1;
          return { status: 503, body: { status: 'unavailable' } };
        },
      },
    });

    const { result } = await renderHook(() => useHealthQuery(), {
      wrapper: createWrapper(apiClient, createQueryClient({ retryDelay: 0 })),
    });

    await expect.poll(() => result.current.isError).toBe(true);
    expect(calls).toBe(2);
  });

  test('recovers when refetched after a failure', async () => {
    let calls = 0;
    const apiClient = createMockApiClient({
      '/healthz': {
        get: () => {
          calls += 1;
          if (calls === 1) {
            return { status: 503, body: { status: 'unavailable' } };
          }
          return { status: 200, body: { status: 'ok' } };
        },
      },
    });

    const { result, act } = await renderHook(
      () => {
        const query = useHealthQuery();
        return {
          isError: query.isError,
          isSuccess: query.isSuccess,
          data: query.data,
          refetch: query.refetch,
        };
      },
      {
        wrapper: createWrapper(apiClient),
      },
    );

    await expect.poll(() => result.current.isError).toBe(true);
    await act(async () => {
      await result.current.refetch();
    });
    expect(result.current.isSuccess).toBe(true);
    expect(result.current.data).toEqual({ status: 'ok' });
    expect(calls).toBe(2);
  });

  test('sends a same-origin GET /healthz request', async () => {
    let capturedMethod = '';
    let capturedUrl = '';
    const apiClient = createMockApiClient({
      '/healthz': {
        get: (request) => {
          capturedMethod = request.method;
          capturedUrl = request.url;
          return { status: 200, body: { status: 'ok' } };
        },
      },
    });

    const { result } = await renderHook(() => useHealthQuery(), {
      wrapper: createWrapper(apiClient),
    });

    await expect.poll(() => result.current.isSuccess).toBe(true);
    expect(capturedMethod).toBe('GET');
    const url = new URL(capturedUrl, window.location.origin);
    expect(url.origin).toBe(window.location.origin);
    expect(url.pathname).toBe('/healthz');
  });
});
