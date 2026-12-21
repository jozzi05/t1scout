// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
import { Badge } from './Badge';

const unreadCount = 3;

function LabelledBadgeSample() {
  const { t } = useTranslation();
  return (
    <Badge label={t('catalog.sample.badgeLabel', { count: unreadCount })}>{unreadCount}</Badge>
  );
}

function HighlightBadgeSample() {
  const { t } = useTranslation();
  return <Badge>{t('catalog.sample.badgeHighlight')}</Badge>;
}

export default {
  name: 'Badge',
  states: [
    { id: 'with-label', render: () => <LabelledBadgeSample /> },
    { id: 'without-label', render: () => <HighlightBadgeSample /> },
  ],
} satisfies CatalogEntry;
