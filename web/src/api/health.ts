import { queryOptions, useQuery } from '@tanstack/react-query';

import { useApiClient, type ApiClient } from './client';
import type { components } from './schema';

export type HealthResponse = components['schemas']['HealthResponse'];

export const healthQueryKey = ['health'] as const;

/** A server that is switched off often gives no answer at all; without a limit the browser waits for minutes. */
export const HEALTH_TIMEOUT_MS = 10_000;

export function healthQueryOptions(client: ApiClient) {
  return queryOptions({
    queryKey: healthQueryKey,
    queryFn: async (): Promise<HealthResponse> => {
      const { data } = await client.GET('/healthz', {
        // Not combined with the query's own signal: `AbortSignal.any` is missing in iOS 16, which we support.
        signal: AbortSignal.timeout(HEALTH_TIMEOUT_MS),
      });
      if (!data) {
        throw new Error('Missing /healthz response body');
      }
      return data;
    },
  });
}

export function useHealthQuery() {
  const client = useApiClient();
  return useQuery(healthQueryOptions(client));
}
