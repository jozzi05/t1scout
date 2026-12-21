export type ToneMarkTone = 'info' | 'success' | 'warning' | 'critical';

export interface ToneMarkProps {
  tone: ToneMarkTone;
  className?: string;
  'data-testid'?: string;
}

const defaultClasses = 'size-4 shrink-0';

function InfoPaths() {
  return (
    <>
      <circle cx="8" cy="8" r="6" />
      <path d="M8 7.5 V11" />
      <path d="M8 5 H8.01" />
    </>
  );
}

function SuccessPaths() {
  return <path d="M3.5 8.5 6.5 11.5 12.5 4.5" />;
}

function WarningPaths() {
  return (
    <>
      <path d="M8 2.5 14.5 13.5 H1.5 Z" />
      <path d="M8 6.5 V10" />
      <path d="M8 12 H8.01" />
    </>
  );
}

function CriticalPaths() {
  return (
    <>
      <path d="M5.5 2 H10.5 L14 5.5 V10.5 L10.5 14 H5.5 L2 10.5 V5.5 Z" />
      <path d="M6 6 L10 10 M10 6 L6 10" />
    </>
  );
}

const markPaths = {
  info: InfoPaths,
  success: SuccessPaths,
  warning: WarningPaths,
  critical: CriticalPaths,
} as const;

/**
 * Decorative tone mark (`aria-hidden`) shared by `Pill`, `Alert` and `Toast`. Always pair with
 * a translated tone word so tone is never conveyed by colour or shape alone.
 */
export function ToneMark({ tone, className, 'data-testid': testId }: ToneMarkProps) {
  const Paths = markPaths[tone];
  return (
    <svg
      data-testid={testId}
      className={className ? `${defaultClasses} ${className}` : defaultClasses}
      viewBox="0 0 16 16"
      aria-hidden="true"
      fill="none"
      stroke="currentColor"
      strokeWidth={2}
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <Paths />
    </svg>
  );
}
