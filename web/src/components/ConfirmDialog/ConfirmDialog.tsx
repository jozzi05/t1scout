import { useTranslation } from 'react-i18next';

import { Button } from '../Button/Button';
import { Dialog } from '../Dialog/Dialog';

export type ConfirmDialogTone = 'default' | 'danger';

export interface ConfirmDialogProps {
  title: string;
  message: string;
  confirmLabel: string;
  cancelLabel?: string;
  tone?: ConfirmDialogTone;
  onConfirm: () => void;
  isOpen?: boolean;
  onOpenChange?: (isOpen: boolean) => void;
  'data-testid'?: string;
}

/**
 * Synchronous confirmation alert dialog built on `Dialog` and `Button`.
 * Initial focus lands on Cancel (safe default for destructive actions).
 * Pressing Confirm calls `onConfirm` once and closes; the caller shows progress or errors on the page.
 */
export function ConfirmDialog({
  title,
  message,
  confirmLabel,
  cancelLabel,
  tone = 'default',
  onConfirm,
  isOpen,
  onOpenChange,
  'data-testid': testId = 'confirm-dialog',
}: ConfirmDialogProps) {
  const { t } = useTranslation();

  return (
    <Dialog
      role="alertdialog"
      title={title}
      description={message}
      data-testid={testId}
      {...(isOpen !== undefined ? { isOpen } : {})}
      {...(onOpenChange !== undefined ? { onOpenChange } : {})}
      actions={({ close }) => (
        <>
          <Button
            variant="secondary"
            // eslint-disable-next-line jsx-a11y-x/no-autofocus -- WAI-ARIA alertdialog: focus Cancel first for safe default.
            autoFocus
            data-testid="confirm-dialog-cancel"
            onPress={close}
          >
            {cancelLabel ?? t('common.action.cancel')}
          </Button>
          <Button
            variant={tone === 'danger' ? 'danger' : 'primary'}
            data-testid="confirm-dialog-confirm"
            onPress={() => {
              onConfirm();
              close();
            }}
          >
            {confirmLabel}
          </Button>
        </>
      )}
    />
  );
}
