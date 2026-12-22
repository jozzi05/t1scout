// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
import { Text } from '../Text/Text';
import { Disclosure, type DisclosureProps } from './Disclosure';

function DisclosureSample(props: Omit<DisclosureProps, 'title' | 'children'>) {
  const { t } = useTranslation();
  return (
    <Disclosure title={t('catalog.sample.disclosureTitle')} {...props}>
      <Text>{t('catalog.sample.disclosureBody')}</Text>
    </Disclosure>
  );
}

export default {
  name: 'Disclosure',
  states: [
    { id: 'collapsed', render: () => <DisclosureSample /> },
    { id: 'expanded', render: () => <DisclosureSample defaultExpanded /> },
  ],
} satisfies CatalogEntry;
