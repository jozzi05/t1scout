export interface CheckMarkProps {
  className?: string;
  'data-testid'?: string;
}

const defaultClasses = 'size-4 shrink-0';

/**
 * Decorative check mark (`aria-hidden`) shared by `Checkbox` and `Switch` so selected state is
 * never conveyed by colour alone.
 */
export function CheckMark({ className, 'data-testid': testId }: CheckMarkProps) {
  return (
    <svg
      data-testid={testId}
      className={className ?? defaultClasses}
      viewBox="0 0 16 16"
      aria-hidden="true"
      fill="none"
      stroke="currentColor"
      strokeWidth={2.5}
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <path d="M3 8.5 6.5 12 13 4.5" />
    </svg>
  );
}
