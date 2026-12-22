import { useTranslation } from 'react-i18next';

import { ErrorState } from '../components/ErrorState/ErrorState';
import { Heading } from '../components/Heading/Heading';

export interface RouteErrorFallbackProps {
  isChunkError: boolean;
  onReload: () => void;
  onRetry: () => void;
}

/**
 * Fallback rendered when a route fails to load or throws during render. Never displays raw
 * `Error.message`, URLs, or stack traces.
 */
export function RouteErrorFallback({ isChunkError, onReload, onRetry }: RouteErrorFallbackProps) {
  const { t } = useTranslation();

  return (
    <>
      <Heading level={1} data-testid="route-error-heading">
        {t('routeError.title')}
      </Heading>
      <ErrorState
        data-testid="route-error-state"
        title={t('routeError.stateTitle')}
        onRetry={isChunkError ? onReload : onRetry}
      >
        {t('routeError.body')}
      </ErrorState>
    </>
  );
}
