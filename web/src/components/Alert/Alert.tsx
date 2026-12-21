import { useLayoutEffect, useState, type ReactNode } from 'react';
import { useTranslation } from 'react-i18next';

import { Button } from '../Button/Button';
import { CloseMark } from '../Marks/CloseMark';
import { ToneMark } from '../Marks/ToneMark';

export type AlertTone = 'info' | 'warning' | 'critical';

export interface AlertProps {
  tone: AlertTone;
  /** Short, caller-translated title. Rendered as `<p>`, never a heading. */
  title: ReactNode;
  /** Optional body text. */
  children?: ReactNode;
  /** Optional catalog `Button` action. */
  action?: ReactNode;
  /** When set, shows an icon-only dismiss button. The caller moves focus if needed. */
  onDismiss?: () => void;
  /**
   * Default `false` (static banners are not live regions). Set `true` only for banners inserted
   * after a user action; never on page load, never for glucose values or alarms.
   */
  announce?: boolean;
  'data-testid'?: string;
}

const layoutClasses = 'flex w-full items-start gap-3 rounded-md p-4';

const toneClasses: Record<AlertTone, string> = {
  info: 'border border-border bg-surface-raised text-on-surface',
  warning: 'border border-transparent bg-warning text-on-warning forced-colors:border-border',
  critical: 'border border-transparent bg-danger text-on-danger forced-colors:border-border',
};

const toneMarkClasses: Record<AlertTone, string> = {
  info: 'text-primary',
  warning: '',
  critical: '',
};

const toneKeys: Record<AlertTone, 'tone.info' | 'tone.warning' | 'tone.critical'> = {
  info: 'tone.info',
  warning: 'tone.warning',
  critical: 'tone.critical',
};

const contentClasses = 'flex min-w-0 flex-1 items-start gap-3';
const textColumnClasses = 'flex min-w-0 flex-1 flex-col gap-1';
const titleClasses = 'text-base font-semibold';
const bodyClasses = 'text-base';
const actionClasses = 'pt-2';
const dismissWrapClasses = 'shrink-0 rounded-md bg-surface-raised';

/**
 * Persistent inline banner (`info`, `warning`, `critical`). Tone is never conveyed by colour
 * alone: every banner includes a `ToneMark` and a translated screen-reader tone word before the
 * title. Not a live region unless `announce` is `true` on mount.
 */
export function Alert({
  tone,
  title,
  children,
  action,
  onDismiss,
  announce = false,
  'data-testid': testId = 'alert',
}: AlertProps) {
  const { t } = useTranslation();
  const [role] = useState<'alert' | 'status' | undefined>(() =>
    announce ? (tone === 'critical' ? 'alert' : 'status') : undefined,
  );
  const [hidden, setHidden] = useState(announce);

  // Match React Aria's live-region trick: mount content aria-hidden and unhide in layout effect
  // so screen readers announce the newly inserted banner text.
  useLayoutEffect(() => {
    if (hidden) {
      // Intentional two-pass mount so screen readers announce the newly inserted live region.
      // eslint-disable-next-line react-hooks/set-state-in-effect
      setHidden(false);
    }
  }, [hidden]);

  return (
    <div data-testid={testId} role={role} className={`${layoutClasses} ${toneClasses[tone]}`}>
      <div data-testid="alert-content" aria-hidden={hidden || undefined} className={contentClasses}>
        <ToneMark tone={tone} data-testid="alert-tone" className={toneMarkClasses[tone]} />
        <div className={textColumnClasses}>
          <p data-testid="alert-title" className={titleClasses}>
            <span data-testid="alert-tone-word" className="sr-only">
              {t(toneKeys[tone])}
            </span>{' '}
            {title}
          </p>
          {children !== undefined && (
            <div data-testid="alert-body" className={bodyClasses}>
              {children}
            </div>
          )}
          {action !== undefined && (
            <div data-testid="alert-action" className={actionClasses}>
              {action}
            </div>
          )}
        </div>
      </div>
      {onDismiss !== undefined && (
        <div className={tone === 'info' ? 'shrink-0' : dismissWrapClasses}>
          <Button
            variant="quiet"
            onPress={onDismiss}
            aria-label={t('alert.dismiss')}
            data-testid="alert-dismiss"
          >
            <CloseMark />
          </Button>
        </div>
      )}
    </div>
  );
}
