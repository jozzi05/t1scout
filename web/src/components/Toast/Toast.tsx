import { useEffect, useMemo, useState, useSyncExternalStore, type ReactNode } from 'react';
import {
  Text,
  UNSTABLE_Toast as AriaToast,
  UNSTABLE_ToastContent as AriaToastContent,
  UNSTABLE_ToastQueue as AriaToastQueue,
  UNSTABLE_ToastRegion as AriaToastRegion,
} from 'react-aria-components';
import { useTranslation } from 'react-i18next';

import { Button } from '../Button/Button';
import { CloseMark } from '../Marks/CloseMark';
import { ToneMark } from '../Marks/ToneMark';
import { ToastContext, type ToastApi, type ToastMessage, type ToastTone } from './useToast';

export type { ToastApi, ToastMessage, ToastTone } from './useToast';

const AUTO_CLOSE_MS = 6000;
const MAX_VISIBLE_TOASTS = 3;

const regionClasses =
  'fixed inset-x-4 bottom-4 z-50 flex flex-col gap-2 outline-none sm:inset-x-auto sm:end-4 sm:w-full sm:max-w-sm';

const toastBaseClasses = 'flex w-full items-start gap-3 rounded-md p-4 shadow-md outline-none';

const toastToneClasses: Record<ToastTone, string> = {
  info: 'border border-border bg-surface-raised text-on-surface',
  success: 'border border-transparent bg-success text-on-success forced-colors:border-border',
  warning: 'border border-transparent bg-warning text-on-warning forced-colors:border-border',
  critical: 'border border-transparent bg-danger text-on-danger forced-colors:border-border',
};

const toneMarkClasses: Record<ToastTone, string> = {
  info: 'text-primary',
  success: '',
  warning: '',
  critical: '',
};

const toneKeys: Record<ToastTone, 'tone.info' | 'tone.success' | 'tone.warning' | 'tone.critical'> =
  {
    info: 'tone.info',
    success: 'tone.success',
    warning: 'tone.warning',
    critical: 'tone.critical',
  };

const contentClasses = 'flex min-w-0 flex-1 items-start gap-3';
const textColumnClasses = 'flex min-w-0 flex-1 flex-col gap-1';
const titleClasses = 'text-base font-semibold';
const descriptionClasses = 'text-sm';
const dismissWrapClasses = 'shrink-0 rounded-md bg-surface-raised';

export interface ToastProviderProps {
  children: ReactNode;
}

/**
 * Owns an isolated toast queue (newest first, up to 3 visible) and renders the portalled
 * `ToastRegion` landmark while toasts are present. `info` and `success` auto-close after 6 s
 * (paused on hover/focus); `warning` and `critical` never auto-close.
 */
export function ToastProvider({ children }: ToastProviderProps) {
  const { t } = useTranslation();
  const [queue] = useState(
    () => new AriaToastQueue<ToastMessage>({ maxVisibleToasts: MAX_VISIBLE_TOASTS }),
  );

  useEffect(() => {
    return () => {
      queue.clear();
    };
  }, [queue]);

  // Mount ToastRegion only while toasts exist so React Aria's useLandmark registers the live
  // DOM node for F6 navigation (in RAC 1.23 ToastRegion returns null while empty, so ref.current
  // is null on initial mount and useLandmark never registers it).
  const hasToasts = useSyncExternalStore(
    (onStoreChange) => queue.subscribe(onStoreChange),
    () => queue.visibleToasts.length > 0,
  );

  const api = useMemo<ToastApi>(
    () => ({
      show(content: ToastMessage): string {
        if (content.tone === 'info' || content.tone === 'success') {
          return queue.add(content, { timeout: AUTO_CLOSE_MS });
        }
        return queue.add(content);
      },
      close(key: string): void {
        queue.close(key);
      },
    }),
    [queue],
  );

  return (
    <ToastContext.Provider value={api}>
      {children}
      {hasToasts && (
        <AriaToastRegion
          queue={queue}
          aria-label={t('toast.region')}
          data-testid="toast-region"
          className={regionClasses}
        >
          {({ toast }) => {
            const { tone, title, description } = toast.content;
            return (
              <AriaToast
                toast={toast}
                data-testid="toast"
                className={`${toastBaseClasses} ${toastToneClasses[tone]}`}
              >
                <AriaToastContent data-testid="toast-content" className={contentClasses}>
                  <ToneMark
                    tone={tone}
                    data-testid="toast-tone"
                    className={toneMarkClasses[tone]}
                  />
                  <div className={textColumnClasses}>
                    <Text slot="title" data-testid="toast-title" className={titleClasses}>
                      <span data-testid="toast-tone-word" className="sr-only">
                        {t(toneKeys[tone])}
                      </span>{' '}
                      {title}
                    </Text>
                    {description !== undefined && (
                      <Text
                        slot="description"
                        data-testid="toast-description"
                        className={descriptionClasses}
                      >
                        {description}
                      </Text>
                    )}
                  </div>
                </AriaToastContent>
                <div className={tone === 'info' ? 'shrink-0' : dismissWrapClasses}>
                  <Button
                    slot="close"
                    variant="quiet"
                    aria-label={t('toast.dismiss')}
                    data-testid="toast-dismiss"
                  >
                    <CloseMark />
                  </Button>
                </div>
              </AriaToast>
            );
          }}
        </AriaToastRegion>
      )}
    </ToastContext.Provider>
  );
}
