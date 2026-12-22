import { useTranslation } from 'react-i18next';

import { PlaceholderPage } from './PlaceholderPage';

export default function DashboardPage() {
  const { t } = useTranslation();
  return (
    <PlaceholderPage
      data-testid="dashboard-heading"
      title={t('pages.dashboard.title')}
      body={t('pages.dashboard.placeholder')}
    />
  );
}
