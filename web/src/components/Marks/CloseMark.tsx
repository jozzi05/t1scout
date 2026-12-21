export interface CloseMarkProps {
  'data-testid'?: string;
}

const markClasses = 'size-4 shrink-0';

/**
 * Decorative close icon (`aria-hidden`) for icon-only dismiss buttons. Callers supply the
 * translated `aria-label` on the button itself.
 */
export function CloseMark({ 'data-testid': testId }: CloseMarkProps) {
  return (
    <svg
      data-testid={testId}
      className={markClasses}
      viewBox="0 0 16 16"
      aria-hidden="true"
      fill="none"
      stroke="currentColor"
      strokeWidth={2}
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <path d="M4 4 L12 12 M12 4 L4 12" />
    </svg>
  );
}
