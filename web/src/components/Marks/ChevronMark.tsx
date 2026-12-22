export interface ChevronMarkProps {
  className?: string;
  'data-testid'?: string;
}

const defaultClasses = 'size-4 shrink-0';

/**
 * Decorative downward chevron (`aria-hidden`) used by `Select` triggers.
 */
export function ChevronMark({ className, 'data-testid': testId }: ChevronMarkProps) {
  return (
    <svg
      data-testid={testId}
      className={className ?? defaultClasses}
      viewBox="0 0 16 16"
      aria-hidden="true"
      fill="none"
      stroke="currentColor"
      strokeWidth={2}
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <path d="M4 6 L8 10 L12 6" />
    </svg>
  );
}
