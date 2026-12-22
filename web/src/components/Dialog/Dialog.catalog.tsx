// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
import { Button } from '../Button/Button';
import { Text } from '../Text/Text';
import { Dialog, DialogTrigger } from './Dialog';

interface DialogSampleProps {
  'data-testid': string;
  triggerKey:
    | 'catalog.sample.dialogOpen'
    | 'catalog.sample.dialogWithDescription'
    | 'catalog.sample.dialogDismissable';
  withDescription?: boolean;
  isDismissable?: boolean;
}

function DialogSample({
  'data-testid': triggerTestId,
  triggerKey,
  withDescription = false,
  isDismissable = false,
}: DialogSampleProps) {
  const { t } = useTranslation();

  return (
    <DialogTrigger>
      <Button data-testid={triggerTestId}>{t(triggerKey)}</Button>
      <Dialog
        title={t('catalog.sample.dialogTitle')}
        {...(withDescription ? { description: t('catalog.sample.dialogDescription') } : {})}
        isDismissable={isDismissable}
        actions={({ close }) => (
          <Button variant="secondary" data-testid="dialog-close" onPress={close}>
            {t('catalog.sample.close')}
          </Button>
        )}
      >
        <Text>{t('catalog.sample.dialogBody')}</Text>
      </Dialog>
    </DialogTrigger>
  );
}

export default {
  name: 'Dialog',
  states: [
    {
      id: 'default',
      render: () => (
        <DialogSample data-testid="dialog-default-trigger" triggerKey="catalog.sample.dialogOpen" />
      ),
    },
    {
      id: 'description',
      render: () => (
        <DialogSample
          data-testid="dialog-description-trigger"
          triggerKey="catalog.sample.dialogWithDescription"
          withDescription
        />
      ),
    },
    {
      id: 'dismissable',
      render: () => (
        <DialogSample
          data-testid="dialog-dismissable-trigger"
          triggerKey="catalog.sample.dialogDismissable"
          isDismissable
        />
      ),
    },
  ],
} satisfies CatalogEntry;
