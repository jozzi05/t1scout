import { useTranslation } from 'react-i18next';

import { PlaceholderPage } from './PlaceholderPage';

export default function ReportsPage() {
  const { t } = useTranslation();
  return (
    <PlaceholderPage
      data-testid="reports-heading"
      title={t('pages.reports.title')}
      body={t('pages.reports.placeholder')}
    />
  );
}
