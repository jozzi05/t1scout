// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { useLocale } from 'react-aria-components';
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
  const { locale } = useLocale();
  const value = new Intl.NumberFormat(locale, {
    minimumFractionDigits: 1,
    maximumFractionDigits: 1,
  }).format(1.2);
  return (
    <Text data-testid="paragraph">
      <Text as="span" variant="muted" data-testid="inline-text">
        {t('catalog.sample.pillLabel')}
      </Text>{' '}
      {t('field.valueWithUnit', { value, unit: t('common.unit.insulin') })}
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
