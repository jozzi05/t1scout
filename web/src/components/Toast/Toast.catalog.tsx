// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
import { Button } from '../Button/Button';
import { useToast } from './useToast';

function ToastTriggersSample() {
  const { t } = useTranslation();
  const toast = useToast();

  return (
    <div className="flex flex-wrap gap-2">
      <Button
        variant="secondary"
        data-testid="toast-trigger-info"
        onPress={() => {
          toast.show({
            tone: 'info',
            title: t('catalog.sample.toastInfoTitle'),
            description: t('catalog.sample.toastInfoDescription'),
          });
        }}
      >
        {t('catalog.sample.toastInfoTrigger')}
      </Button>
      <Button
        variant="secondary"
        data-testid="toast-trigger-success"
        onPress={() => {
          toast.show({
            tone: 'success',
            title: t('catalog.sample.toastSuccessTitle'),
            description: t('catalog.sample.toastSuccessDescription'),
          });
        }}
      >
        {t('catalog.sample.toastSuccessTrigger')}
      </Button>
      <Button
        variant="secondary"
        data-testid="toast-trigger-warning"
        onPress={() => {
          toast.show({
            tone: 'warning',
            title: t('catalog.sample.toastWarningTitle'),
            description: t('catalog.sample.toastWarningDescription'),
          });
        }}
      >
        {t('catalog.sample.toastWarningTrigger')}
      </Button>
      <Button
        variant="danger"
        data-testid="toast-trigger-critical"
        onPress={() => {
          toast.show({
            tone: 'critical',
            title: t('catalog.sample.toastCriticalTitle'),
            description: t('catalog.sample.toastCriticalDescription'),
          });
        }}
      >
        {t('catalog.sample.toastCriticalTrigger')}
      </Button>
    </div>
  );
}

export default {
  name: 'Toast',
  states: [{ id: 'default', render: () => <ToastTriggersSample /> }],
} satisfies CatalogEntry;
