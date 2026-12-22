import { useTranslation } from 'react-i18next';

import { PlaceholderPage } from './PlaceholderPage';

export default function TreatmentsPage() {
  const { t } = useTranslation();
  return (
    <PlaceholderPage
      data-testid="treatments-heading"
      title={t('pages.treatments.title')}
      body={t('pages.treatments.placeholder')}
    />
  );
}
