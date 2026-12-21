// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
import { Button } from '../Button/Button';
import { EmptyState } from './EmptyState';

function DefaultEmptyState() {
  const { t } = useTranslation();
  return (
    <EmptyState title={t('catalog.sample.emptyStateTitle')}>
      {t('catalog.sample.emptyStateBody')}
    </EmptyState>
  );
}

function EmptyStateWithAction() {
  const { t } = useTranslation();
  return (
    <EmptyState
      title={t('catalog.sample.emptyStateTitle')}
      action={<Button>{t('catalog.sample.emptyStateAction')}</Button>}
    >
      {t('catalog.sample.emptyStateBody')}
    </EmptyState>
  );
}

function LongTextEmptyState() {
  const { t } = useTranslation();
  return (
    <EmptyState title={t('catalog.sample.emptyStateLongTitle')}>
      {t('catalog.sample.emptyStateLongBody')}
    </EmptyState>
  );
}

export default {
  name: 'EmptyState',
  states: [
    { id: 'default', render: () => <DefaultEmptyState /> },
    { id: 'with-action', render: () => <EmptyStateWithAction /> },
    { id: 'long-text', render: () => <LongTextEmptyState /> },
  ],
} satisfies CatalogEntry;
