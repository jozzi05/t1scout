import { useEffect, useMemo, useState, useSyncExternalStore, type ReactNode } from 'react';
import {
  Text,
  UNSTABLE_Toast as AriaToast,
  UNSTABLE_ToastContent as AriaToastContent,
  UNSTABLE_ToastQueue as AriaToastQueue,
  UNSTABLE_ToastRegion as AriaToastRegion,
} from 'react-aria-components';
import { useTranslation } from 'react-i18next';

import { ToneMessage } from '../ToneMessage/ToneMessage';
import { ToastContext, type ToastApi, type ToastMessage, type ToastTone } from './useToast';

export type { ToastApi, ToastMessage, ToastTone } from './useToast';

const AUTO_CLOSE_MS = 6000;
const MAX_VISIBLE_TOASTS = 3;

const regionClasses =
  'fixed inset-x-4 bottom-4 z-50 flex flex-col gap-2 outline-none sm:inset-x-auto sm:end-4 sm:w-full sm:max-w-sm data-focus-visible:outline-solid data-focus-visible:outline-2 data-focus-visible:outline-offset-2 data-focus-visible:outline-focus-ring';

const toastBaseClasses =
  'flex w-full items-start gap-3 rounded-toast p-4 shadow-toast outline-none';

const toastToneClasses: Record<ToastTone, string> = {
  info: 'border border-border bg-surface-raised text-on-surface',
  success: 'border border-transparent bg-success text-on-success forced-colors:border-border',
  warning: 'border border-transparent bg-warning text-on-warning forced-colors:border-border',
  critical: 'border border-transparent bg-danger text-on-danger forced-colors:border-border',
};

const toastFocusClasses: Record<ToastTone, string> = {
  info: 'data-focus-visible:outline-solid data-focus-visible:outline-2 data-focus-visible:-outline-offset-4 data-focus-visible:outline-focus-ring',
  success:
    'data-focus-visible:outline-solid data-focus-visible:outline-2 data-focus-visible:-outline-offset-4 data-focus-visible:outline-on-success',
  warning:
    'data-focus-visible:outline-solid data-focus-visible:outline-2 data-focus-visible:-outline-offset-4 data-focus-visible:outline-on-warning',
  critical:
    'data-focus-visible:outline-solid data-focus-visible:outline-2 data-focus-visible:-outline-offset-4 data-focus-visible:outline-on-danger',
};

const descriptionClasses = 'text-sm';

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
                className={`${toastBaseClasses} ${toastToneClasses[tone]} ${toastFocusClasses[tone]}`}
              >
                <ToneMessage
                  testIdPrefix="toast"
                  tone={tone}
                  renderContent={(content, className) => (
                    <AriaToastContent data-testid="toast-content" className={className}>
                      {content}
                    </AriaToastContent>
                  )}
                  title={(toneWord, className) => (
                    <Text slot="title" data-testid="toast-title" className={className}>
                      {toneWord} {title}
                    </Text>
                  )}
                  description={
                    description !== undefined ? (
                      <Text
                        slot="description"
                        data-testid="toast-description"
                        className={descriptionClasses}
                      >
                        {description}
                      </Text>
                    ) : undefined
                  }
                  dismiss={{ label: t('toast.dismiss'), slot: 'close' }}
                />
              </AriaToast>
            );
          }}
        </AriaToastRegion>
      )}
    </ToastContext.Provider>
  );
}
