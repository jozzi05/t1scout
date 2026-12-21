import type { ReactNode } from 'react';

export interface BadgeProps {
  children: ReactNode;
  /**
   * Caller-translated accessible text (use plural keys for counts). When set, the visible
   * content is hidden from assistive technology and this label is read instead.
   */
  label?: string;
  'data-testid'?: string;
}

const badgeClasses =
  'inline-flex items-center rounded-full border border-transparent bg-accent px-2 text-sm text-on-accent';

/**
 * Count or short highlight shown next to something. Pass `label` for bare numbers so the
 * reading is not just "3".
 */
export function Badge({ children, label, 'data-testid': testId = 'badge' }: BadgeProps) {
  if (label !== undefined) {
    return (
      <span data-testid={testId} className={badgeClasses}>
        <span data-testid="badge-count" aria-hidden="true">
          {children}
        </span>
        <span className="sr-only" data-testid="badge-label">
          {label}
        </span>
      </span>
    );
  }

  return (
    <span data-testid={testId} className={badgeClasses}>
      {children}
    </span>
  );
}
