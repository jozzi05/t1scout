// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
import { Text } from './Text';

function BodySample() {
  const { t } = useTranslation();
  return <Text>{t('catalog.sample.cardBody')}</Text>;
}

function MutedSample() {
  const { t } = useTranslation();
  return <Text variant="muted">{t('app.tagline')}</Text>;
}

function SmallSample() {
  const { t } = useTranslation();
  return <Text variant="small">{t('catalog.sample.dialogDescription')}</Text>;
}

function InlineSpanSample() {
  const { t } = useTranslation();
  return (
    <Text data-testid="paragraph">
      <Text as="span" variant="muted" data-testid="inline-text">
        {t('catalog.sample.pillLabel')}
      </Text>{' '}
      {t('catalog.sample.pillValue')}
    </Text>
  );
}

export default {
  name: 'Text',
  states: [
    { id: 'body', render: () => <BodySample /> },
    { id: 'muted', render: () => <MutedSample /> },
    { id: 'small', render: () => <SmallSample /> },
    { id: 'inline-span', render: () => <InlineSpanSample /> },
  ],
} satisfies CatalogEntry;
