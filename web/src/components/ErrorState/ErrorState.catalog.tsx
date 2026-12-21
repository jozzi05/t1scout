// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
import { ErrorState } from './ErrorState';

function DefaultErrorState() {
  const { t } = useTranslation();
  return <ErrorState>{t('catalog.sample.errorStateBody')}</ErrorState>;
}

function CustomTitleErrorState() {
  const { t } = useTranslation();
  return (
    <ErrorState title={t('catalog.sample.errorStateCustomTitle')}>
      {t('catalog.sample.errorStateBody')}
    </ErrorState>
  );
}

function RetryErrorState({ retrying = false }: { retrying?: boolean }) {
  const { t } = useTranslation();
  return (
    <ErrorState onRetry={() => undefined} isRetrying={retrying}>
      {t('catalog.sample.errorStateBody')}
    </ErrorState>
  );
}

export default {
  name: 'ErrorState',
  states: [
    { id: 'default', render: () => <DefaultErrorState /> },
    { id: 'custom-title', render: () => <CustomTitleErrorState /> },
    { id: 'with-retry', render: () => <RetryErrorState /> },
    { id: 'retrying', render: () => <RetryErrorState retrying /> },
  ],
} satisfies CatalogEntry;
