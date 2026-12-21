// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
import { Button } from '../Button/Button';
import { DialogTrigger } from '../Dialog/Dialog';
import { ConfirmDialog, type ConfirmDialogTone } from './ConfirmDialog';

interface ConfirmSampleProps {
  'data-testid': string;
  triggerKey: 'catalog.sample.confirmDefaultTrigger' | 'catalog.sample.confirmDangerTrigger';
  titleKey: 'catalog.sample.confirmDefaultTitle' | 'catalog.sample.confirmDangerTitle';
  messageKey: 'catalog.sample.confirmDefaultMessage' | 'catalog.sample.confirmDangerMessage';
  confirmKey: 'catalog.sample.confirmDefaultLabel' | 'catalog.sample.confirmDangerLabel';
  tone: ConfirmDialogTone;
}

function ConfirmSample({
  'data-testid': triggerTestId,
  triggerKey,
  titleKey,
  messageKey,
  confirmKey,
  tone,
}: ConfirmSampleProps) {
  const { t } = useTranslation();

  return (
    <DialogTrigger>
      <Button variant={tone === 'danger' ? 'danger' : 'primary'} data-testid={triggerTestId}>
        {t(triggerKey)}
      </Button>
      <ConfirmDialog
        title={t(titleKey)}
        message={t(messageKey)}
        confirmLabel={t(confirmKey)}
        tone={tone}
        onConfirm={() => {
          // Sample catalog action has no side effect.
        }}
      />
    </DialogTrigger>
  );
}

export default {
  name: 'ConfirmDialog',
  states: [
    {
      id: 'default',
      render: () => (
        <ConfirmSample
          data-testid="confirm-default-trigger"
          triggerKey="catalog.sample.confirmDefaultTrigger"
          titleKey="catalog.sample.confirmDefaultTitle"
          messageKey="catalog.sample.confirmDefaultMessage"
          confirmKey="catalog.sample.confirmDefaultLabel"
          tone="default"
        />
      ),
    },
    {
      id: 'danger',
      render: () => (
        <ConfirmSample
          data-testid="confirm-danger-trigger"
          triggerKey="catalog.sample.confirmDangerTrigger"
          titleKey="catalog.sample.confirmDangerTitle"
          messageKey="catalog.sample.confirmDangerMessage"
          confirmKey="catalog.sample.confirmDangerLabel"
          tone="danger"
        />
      ),
    },
  ],
} satisfies CatalogEntry;
