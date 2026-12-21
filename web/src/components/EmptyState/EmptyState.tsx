import type { ReactNode } from 'react';

import { Card } from '../Card/Card';

export interface EmptyStateProps {
  /** Caller-translated title, for example "No readings yet". */
  title: ReactNode;
  /** Caller-translated explanation. */
  children?: ReactNode;
  /** Optional catalog `Button` (or other control) for the next step. */
  action?: ReactNode;
  'data-testid'?: string;
}

const contentClasses = 'flex flex-col items-center gap-3 text-center';
const titleClasses = 'font-semibold text-on-surface';
const bodyClasses = 'max-w-full text-muted';
const actionClasses = 'flex justify-center';

/**
 * Steady empty region: a title, optional explanation and optional action inside a `Card`.
 * Not a live region, not a landmark and not a heading; the page owns the document outline.
 */
export function EmptyState({
  title,
  children,
  action,
  'data-testid': testId = 'empty-state',
}: EmptyStateProps) {
  const hasBody = children != null && children !== false && children !== '';
  const hasAction = action != null;

  return (
    <Card data-testid={testId}>
      <div className={contentClasses}>
        <p data-testid="empty-state-title" className={titleClasses}>
          {title}
        </p>
        {hasBody && (
          <p data-testid="empty-state-body" className={bodyClasses}>
            {children}
          </p>
        )}
        {hasAction && (
          <div data-testid="empty-state-action" className={actionClasses}>
            {action}
          </div>
        )}
      </div>
    </Card>
  );
}
