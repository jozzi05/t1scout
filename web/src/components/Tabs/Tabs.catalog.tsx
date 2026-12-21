// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
import { Tabs, type TabItem } from './Tabs';

function DefaultTabsSample() {
  const { t } = useTranslation();
  const items: TabItem[] = [
    {
      id: 'day',
      title: t('catalog.sample.tabDay'),
      content: <p>{t('catalog.sample.tabDayBody')}</p>,
    },
    {
      id: 'week',
      title: t('catalog.sample.tabWeek'),
      content: <p>{t('catalog.sample.tabWeekBody')}</p>,
    },
    {
      id: 'month',
      title: t('catalog.sample.tabMonth'),
      content: <p>{t('catalog.sample.tabMonthBody')}</p>,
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
      content: <p>{t('catalog.sample.tabDayBody')}</p>,
    },
    {
      id: 'week',
      title: t('catalog.sample.tabWeek'),
      content: <p>{t('catalog.sample.tabWeekBody')}</p>,
    },
    {
      id: 'month',
      title: t('catalog.sample.tabMonth'),
      content: <p>{t('catalog.sample.tabMonthBody')}</p>,
    },
    {
      id: 'quarter',
      title: t('catalog.sample.tabQuarter'),
      content: <p>{t('catalog.sample.tabQuarterBody')}</p>,
    },
    {
      id: 'half-year',
      title: t('catalog.sample.tabHalfYear'),
      content: <p>{t('catalog.sample.tabHalfYearBody')}</p>,
    },
    {
      id: 'year',
      title: t('catalog.sample.tabYear'),
      content: <p>{t('catalog.sample.tabYearBody')}</p>,
    },
    {
      id: 'patterns',
      title: t('catalog.sample.tabPatterns'),
      content: <p>{t('catalog.sample.tabPatternsBody')}</p>,
    },
    {
      id: 'statistics',
      title: t('catalog.sample.tabStatistics'),
      content: <p>{t('catalog.sample.tabStatisticsBody')}</p>,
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
