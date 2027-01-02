import { useId, type ReactNode } from 'react';
import {
  Dialog as AriaDialog,
  DialogTrigger,
  Heading,
  Modal,
  ModalOverlay,
  type DialogProps as AriaDialogProps,
} from 'react-aria-components';

import { headingSizeClasses } from '../Heading/headingStyles';

export { DialogTrigger };

export type DialogRenderContent = ReactNode | ((renderProps: { close: () => void }) => ReactNode);

export type DialogProps = Omit<AriaDialogProps, 'className' | 'style' | 'children'> & {
  title: string;
  description?: string;
  children?: DialogRenderContent;
  actions?: DialogRenderContent;
  isDismissable?: boolean;
  isOpen?: boolean;
  onOpenChange?: (isOpen: boolean) => void;
  'data-testid'?: string;
};

const overlayClasses = 'fixed inset-0 z-50 overflow-y-auto bg-scrim';
const modalClasses = 'pointer-events-none flex min-h-full items-center justify-center p-4';
const panelClasses =
  'pointer-events-auto flex w-full max-w-lg flex-col gap-4 rounded-dialog border border-border bg-surface-raised p-4 text-on-surface shadow-dialog outline-none sm:p-6';
const titleClasses = `${headingSizeClasses.subsection} text-on-surface`;
const descriptionClasses = 'text-base text-muted';
const bodyClasses = 'text-base text-on-surface';
const actionsClasses = 'flex flex-wrap justify-end gap-2';

function renderSlot(content: DialogRenderContent, close: () => void): ReactNode {
  return typeof content === 'function' ? content({ close }) : content;
}

/**
 * Modal dialog built on React Aria `ModalOverlay`, `Modal`, `Dialog` and `Heading`.
 * Pair with `DialogTrigger` for uncontrolled use, or pass `isOpen` / `onOpenChange`.
 * Outside click does not dismiss by default; Escape always closes, so a dialog never
 * protects unsaved form input by itself.
 */
export function Dialog({
  title,
  description,
  children,
  actions,
  isDismissable = false,
  isOpen,
  onOpenChange,
  'data-testid': testId = 'dialog',
  ...props
}: DialogProps) {
  const descriptionId = useId();

  return (
    <ModalOverlay
      isDismissable={isDismissable}
      {...(isOpen !== undefined ? { isOpen } : {})}
      {...(onOpenChange !== undefined ? { onOpenChange } : {})}
      data-testid="dialog-overlay"
      className={overlayClasses}
    >
      <Modal className={modalClasses}>
        <AriaDialog
          {...props}
          {...(description !== undefined ? { 'aria-describedby': descriptionId } : {})}
          data-testid={testId}
          className={panelClasses}
        >
          {({ close }) => (
            <>
              <Heading slot="title" level={2} data-testid="dialog-title" className={titleClasses}>
                {title}
              </Heading>
              {description !== undefined && (
                <p
                  id={descriptionId}
                  data-testid="dialog-description"
                  className={descriptionClasses}
                >
                  {description}
                </p>
              )}
              {children !== undefined && (
                <div data-testid="dialog-body" className={bodyClasses}>
                  {renderSlot(children, close)}
                </div>
              )}
              {actions !== undefined && (
                <div data-testid="dialog-actions" className={actionsClasses}>
                  {renderSlot(actions, close)}
                </div>
              )}
            </>
          )}
        </AriaDialog>
      </Modal>
    </ModalOverlay>
  );
}
