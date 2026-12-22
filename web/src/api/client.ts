import createClient, { type Middleware } from 'openapi-fetch';
import { createContext, createElement, useContext, type ReactNode } from 'react';

import { ApiError } from './errors';
import type { paths } from './schema';

export interface CreateApiClientOptions {
  fetch?: typeof globalThis.fetch;
}

const throwOnErrorStatus: Middleware = {
  onResponse({ response }) {
    if (!response.ok) {
      throw new ApiError(response.status);
    }
    return response;
  },
};

/**
 * Creates a same-origin typed API client (`baseUrl: ''` keeps CSP `connect-src 'self'`).
 * Non-2xx responses reject with `ApiError(response.status)`.
 */
export function createApiClient(options?: CreateApiClientOptions) {
  const client = createClient<paths>({
    baseUrl: '',
    ...(options?.fetch ? { fetch: options.fetch } : {}),
  });
  client.use(throwOnErrorStatus);
  return client;
}

export type ApiClient = ReturnType<typeof createApiClient>;

const ApiClientContext = createContext<ApiClient | null>(null);

export interface ApiClientProviderProps {
  client: ApiClient;
  children: ReactNode;
}

export function ApiClientProvider({ client, children }: ApiClientProviderProps) {
  return createElement(ApiClientContext, { value: client }, children);
}

/** Returns the `ApiClient` provided by `AppProviders`. */
export function useApiClient(): ApiClient {
  const client = useContext(ApiClientContext);
  if (!client) {
    throw new Error('useApiClient must be used inside ApiClientProvider');
  }
  return client;
}
