import { queryOptions, useQuery } from '@tanstack/react-query';

import { useApiClient, type ApiClient } from './client';
import type { components } from './schema';

export type HealthResponse = components['schemas']['HealthResponse'];

export const healthQueryKey = ['health'] as const;

export function healthQueryOptions(client: ApiClient) {
  return queryOptions({
    queryKey: healthQueryKey,
    queryFn: async ({ signal }): Promise<HealthResponse> => {
      const { data } = await client.GET('/healthz', { signal });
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
