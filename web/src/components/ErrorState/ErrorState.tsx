import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';

import { Button } from '../Button/Button';
import { EmptyState } from '../EmptyState/EmptyState';

export interface ErrorStateProps {
  /** Caller-translated title. Defaults to the catalog error title. */
  title?: ReactNode;
  /**
   * Caller-translated detail. Never pass `Error.message`, server text or health values.
   */
  children?: ReactNode;
  /** When set, renders a secondary retry `Button`. */
  onRetry?: () => void;
  /**
   * Passes `isPending` to the retry `Button`.
   * While retrying keep ErrorState with `isRetrying={query.isFetching}` (focus stays on the
   * pending button, presses ignored). When content arrives, the page moves focus to the
   * region's heading.
   */
  isRetrying?: boolean;
  'data-testid'?: string;
}

/**
 * Replaces a region whose data failed to load. Composes `EmptyState` and never renders raw
 * error text. Not an alert: pages that swap content to an error after a user action announce
 * it at page level.
 */
export function ErrorState({
  title,
  children,
  onRetry,
  isRetrying,
  'data-testid': testId = 'error-state',
}: ErrorStateProps) {
  const { t } = useTranslation();

  return (
    <EmptyState
      data-testid={testId}
      title={title ?? t('errorState.title')}
      action={
        onRetry ? (
          <Button
            variant="secondary"
            data-testid="error-state-retry"
            onPress={onRetry}
            isPending={isRetrying === true}
          >
            {t('common.action.retry')}
          </Button>
        ) : undefined
      }
    >
      {children}
    </EmptyState>
  );
}
