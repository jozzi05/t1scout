// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
import { Heading } from './Heading';

function LevelsSample() {
  const { t } = useTranslation();
  return (
    <div className="flex flex-col gap-2">
      <Heading level={1} data-testid="heading-level-1">
        {t('app.name')}
      </Heading>
      <Heading level={2} data-testid="heading-level-2">
        {t('catalog.sample.cardHeading')}
      </Heading>
      <Heading level={3} data-testid="heading-level-3">
        {t('catalog.sample.cardHistoryHeading')}
      </Heading>
      <Heading level={4} data-testid="heading-level-4">
        {t('catalog.sample.disclosureTitle')}
      </Heading>
      <Heading level={5} data-testid="heading-level-5">
        {t('catalog.sample.dialogTitle')}
      </Heading>
      <Heading level={6} data-testid="heading-level-6">
        {t('catalog.sample.tableTitle')}
      </Heading>
    </div>
  );
}

function SizeIndependentSample() {
  const { t } = useTranslation();
  return (
    <Heading level={2} size="label" data-testid="heading-size-label">
      {t('catalog.sample.formLabel')}
    </Heading>
  );
}

export default {
  name: 'Heading',
  states: [
    { id: 'levels', render: () => <LevelsSample /> },
    { id: 'size-independent-of-level', render: () => <SizeIndependentSample /> },
  ],
} satisfies CatalogEntry;
