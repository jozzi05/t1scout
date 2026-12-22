export interface RadioMarkProps {
  className?: string;
  'data-testid'?: string;
}

const defaultClasses = 'size-2.5 shrink-0';

/**
 * Decorative inner dot (`aria-hidden`) used by `RadioGroup` so selected state uses
 * `currentColor` and stays visible in forced-colour modes.
 */
export function RadioMark({ className, 'data-testid': testId }: RadioMarkProps) {
  return (
    <svg
      data-testid={testId}
      className={className ?? defaultClasses}
      viewBox="0 0 10 10"
      aria-hidden="true"
      fill="currentColor"
    >
      <circle cx="5" cy="5" r="5" />
    </svg>
  );
}
