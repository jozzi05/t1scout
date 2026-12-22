import { useTranslation } from 'react-i18next';

import { PlaceholderPage } from './PlaceholderPage';

export default function SettingsPage() {
  const { t } = useTranslation();
  return (
    <PlaceholderPage
      data-testid="settings-heading"
      title={t('pages.settings.title')}
      body={t('pages.settings.placeholder')}
    />
  );
}
