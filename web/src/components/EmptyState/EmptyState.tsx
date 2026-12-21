import type { ReactNode } from 'react';

export interface EmptyStateProps {
  /** Caller-translated title, for example "No readings yet". */
  title: ReactNode;
  /** Caller-translated explanation. */
  children?: ReactNode;
  /** Optional catalog `Button` (or other control) for the next step. */
  action?: ReactNode;
  'data-testid'?: string;
}

const rootClasses = 'flex w-full max-w-full flex-col items-center gap-3 text-center';
const titleClasses = 'font-semibold text-on-surface';
const bodyClasses = 'max-w-full text-muted';
const actionClasses = 'flex justify-center';

/**
 * Steady empty region: a title, optional explanation and optional action. Not a live region
 * and not a heading; the page owns the document outline.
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
    <div data-testid={testId} className={rootClasses}>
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
  );
}
