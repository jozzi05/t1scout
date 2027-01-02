import { useQuery } from '@tanstack/react-query';

import { useApiClient } from '../api/client';
import { isUnreachable } from '../api/errors';
import { healthQueryOptions } from '../api/health';
import { useOnline } from './useOnline';

/** How often the server is checked while it answers. */
export const SERVER_CHECK_INTERVAL_MS = 30_000;
/** How often the server is checked while the last check failed, so the notice goes soon after it is back. */
export const SERVER_RECHECK_INTERVAL_MS = 10_000;

export interface ServerStatus {
  /** `false` only once TanStack Query has given up on a check (after its retry), never on one short failure. */
  reachable: boolean;
  /** When the server last answered `/healthz` successfully; absent if it has not since the page opened. */
  lastAnsweredAt?: Date;
}

/**
 * Checks `/healthz` through TanStack Query: every 30 s (10 s while failing), not in a hidden tab, again on
 * focus and reconnect, and not at all while the device is offline (`useOnline()`), so a load without network
 * never ends in a false "server can't be reached". Network errors, no answer within `HEALTH_TIMEOUT_MS` and
 * 5xx count as unreachable; 401/403 don't.
 */
export function useServerStatus(): ServerStatus {
  const client = useApiClient();
  const online = useOnline();
  const { isError, error, dataUpdatedAt } = useQuery({
    ...healthQueryOptions(client),
    enabled: online,
    // Without data TanStack Query drops the error at the start of every recheck, and the notice would blink.
    initialData: { status: 'unavailable' },
    // Never answered yet: checks at once and keeps `lastAnsweredAt` absent.
    initialDataUpdatedAt: 0,
    refetchInterval: (query) =>
      query.state.status === 'error' ? SERVER_RECHECK_INTERVAL_MS : SERVER_CHECK_INTERVAL_MS,
  });
  return {
    reachable: !(isError && isUnreachable(error)),
    ...(dataUpdatedAt > 0 && { lastAnsweredAt: new Date(dataUpdatedAt) }),
  };
}
