import { Skeleton } from '../components/Skeleton/Skeleton';

/** Pending fallback shown while a lazy route module is loading. */
export function RoutePendingFallback() {
  return <Skeleton shape="text" lines={3} data-testid="route-loading" />;
}
