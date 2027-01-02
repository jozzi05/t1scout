import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';

import { ToneMark, type ToneMarkTone } from '../Marks/ToneMark';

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
  'inline-flex max-w-full items-start gap-1 rounded-pill px-3 py-1 align-middle text-sm';

const toneClasses: Record<PillTone, string> = {
  neutral: 'border border-border bg-surface text-on-surface',
  success: 'border border-transparent bg-success text-on-success',
  warning: 'border border-transparent bg-warning text-on-warning',
  danger: 'border border-transparent bg-danger text-on-danger',
};

const toneKeys = {
  success: 'common.tone.success',
  warning: 'common.tone.warning',
  danger: 'pill.tone.danger',
} as const;

const toneToMark: Record<Exclude<PillTone, 'neutral'>, ToneMarkTone> = {
  success: 'success',
  warning: 'warning',
  danger: 'critical',
};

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

  return (
    <span data-testid={testId} className={`${layoutClasses} ${toneClasses[tone]}`}>
      {tone !== 'neutral' && (
        <>
          <span className="sr-only">{t(toneKeys[tone])}</span>{' '}
          <ToneMark tone={toneToMark[tone]} data-testid="pill-tone" />
        </>
      )}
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
