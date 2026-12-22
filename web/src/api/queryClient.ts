import { QueryClient } from '@tanstack/react-query';

import { ApiError } from './errors';

export interface CreateQueryClientOptions {
  retry?: boolean | ((failureCount: number, error: Error) => boolean);
  retryDelay?: number;
}

/**
 * Default retry policy: retry network errors, 5xx responses, and other non-`ApiError`
 * errors once; never retry 4xx `ApiError` responses.
 */
export function defaultShouldRetry(failureCount: number, error: Error): boolean {
  return failureCount < 1 && !(error instanceof ApiError && error.status < 500);
}

/**
 * Creates a passive `QueryClient` with no global error toasts or `MutationCache` hooks.
 */
export function createQueryClient(options?: CreateQueryClientOptions): QueryClient {
  return new QueryClient({
    defaultOptions: {
      queries: {
        retry: options?.retry ?? defaultShouldRetry,
        ...(options?.retryDelay !== undefined ? { retryDelay: options.retryDelay } : {}),
      },
    },
  });
}
