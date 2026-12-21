import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';

export type PillTone = 'neutral' | 'success' | 'warning' | 'danger';

export interface PillProps {
  tone?: PillTone;
  label?: ReactNode;
  /** Already formatted by the caller (units, locale numbers). */
  children: ReactNode;
  icon?: ReactNode;
  'data-testid'?: string;
}

const layoutClasses =
  'inline-flex max-w-full items-start gap-1 rounded-lg px-3 py-1 align-middle text-sm';

const toneClasses: Record<PillTone, string> = {
  neutral: 'border border-border bg-surface text-on-surface',
  success: 'border border-transparent bg-success text-on-success',
  warning: 'border border-transparent bg-warning text-on-warning',
  danger: 'border border-transparent bg-danger text-on-danger',
};

const toneMarkClasses = 'size-4 shrink-0';

const toneKeys = {
  success: 'pill.tone.success',
  warning: 'pill.tone.warning',
  danger: 'pill.tone.danger',
} as const;

function SuccessMark() {
  return (
    <svg
      data-testid="pill-tone"
      className={toneMarkClasses}
      viewBox="0 0 16 16"
      aria-hidden="true"
      fill="none"
      stroke="currentColor"
      strokeWidth={2}
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <path d="M3.5 8.5 6.5 11.5 12.5 4.5" />
    </svg>
  );
}

function WarningMark() {
  return (
    <svg
      data-testid="pill-tone"
      className={toneMarkClasses}
      viewBox="0 0 16 16"
      aria-hidden="true"
      fill="none"
      stroke="currentColor"
      strokeWidth={2}
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <path d="M8 2.5 14.5 13.5 H1.5 Z" />
      <path d="M8 6.5 V10" />
      <path d="M8 12 H8.01" />
    </svg>
  );
}

function DangerMark() {
  return (
    <svg
      data-testid="pill-tone"
      className={toneMarkClasses}
      viewBox="0 0 16 16"
      aria-hidden="true"
      fill="none"
      stroke="currentColor"
      strokeWidth={2}
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <path d="M5.5 2 H10.5 L14 5.5 V10.5 L10.5 14 H5.5 L2 10.5 V5.5 Z" />
      <path d="M6 6 L10 10 M10 6 L6 10" />
    </svg>
  );
}

const toneMarks = {
  success: SuccessMark,
  warning: WarningMark,
  danger: DangerMark,
} as const;

/**
 * Labelled status or value (for example "IOB 1.2 U"). Tone is never colour alone: non-neutral
 * tones include a mark and a translated tone word. Not a live region; the screen decides
 * `aria-live`.
 */
export function Pill({
  tone = 'neutral',
  label,
  children,
  icon,
  'data-testid': testId = 'pill',
}: PillProps) {
  const { t } = useTranslation();
  const hasLabel = label != null;
  const hasIcon = icon != null;
  const ToneMark = tone === 'neutral' ? undefined : toneMarks[tone];

  return (
    <span data-testid={testId} className={`${layoutClasses} ${toneClasses[tone]}`}>
      {tone !== 'neutral' && (
        <>
          <span className="sr-only">{t(toneKeys[tone])}</span>{' '}
        </>
      )}
      {ToneMark !== undefined && <ToneMark />}
      {hasIcon && (
        <span data-testid="pill-icon" aria-hidden="true">
          {icon}
        </span>
      )}
      <span className="min-w-0">
        {hasLabel && (
          <>
            <span data-testid="pill-label">{label}</span>{' '}
          </>
        )}
        <span data-testid="pill-value">{children}</span>
      </span>
    </span>
  );
}
