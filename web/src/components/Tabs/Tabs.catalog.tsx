// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
import { Text } from '../Text/Text';
import { Tabs, type TabItem } from './Tabs';

function DefaultTabsSample() {
  const { t } = useTranslation();
  const items: TabItem[] = [
    {
      id: 'day',
      title: t('catalog.sample.tabDay'),
      content: <Text>{t('catalog.sample.tabDayBody')}</Text>,
    },
    {
      id: 'week',
      title: t('catalog.sample.tabWeek'),
      content: <Text>{t('catalog.sample.tabWeekBody')}</Text>,
    },
    {
      id: 'month',
      title: t('catalog.sample.tabMonth'),
      content: <Text>{t('catalog.sample.tabMonthBody')}</Text>,
    },
  ];

  return <Tabs label={t('catalog.sample.tabsLabel')} items={items} />;
}

function ManyTabsSample() {
  const { t } = useTranslation();
  const items: TabItem[] = [
    {
      id: 'day',
      title: t('catalog.sample.tabDay'),
      content: <Text>{t('catalog.sample.tabDayBody')}</Text>,
    },
    {
      id: 'week',
      title: t('catalog.sample.tabWeek'),
      content: <Text>{t('catalog.sample.tabWeekBody')}</Text>,
    },
    {
      id: 'month',
      title: t('catalog.sample.tabMonth'),
      content: <Text>{t('catalog.sample.tabMonthBody')}</Text>,
    },
    {
      id: 'quarter',
      title: t('catalog.sample.tabQuarter'),
      content: <Text>{t('catalog.sample.tabQuarterBody')}</Text>,
    },
    {
      id: 'half-year',
      title: t('catalog.sample.tabHalfYear'),
      content: <Text>{t('catalog.sample.tabHalfYearBody')}</Text>,
    },
    {
      id: 'year',
      title: t('catalog.sample.tabYear'),
      content: <Text>{t('catalog.sample.tabYearBody')}</Text>,
    },
    {
      id: 'patterns',
      title: t('catalog.sample.tabPatterns'),
      content: <Text>{t('catalog.sample.tabPatternsBody')}</Text>,
    },
    {
      id: 'statistics',
      title: t('catalog.sample.tabStatistics'),
      content: <Text>{t('catalog.sample.tabStatisticsBody')}</Text>,
    },
  ];

  return <Tabs label={t('catalog.sample.tabsLabel')} items={items} />;
}

export default {
  name: 'Tabs',
  states: [
    { id: 'default', render: () => <DefaultTabsSample /> },
    { id: 'many', render: () => <ManyTabsSample /> },
  ],
} satisfies CatalogEntry;
