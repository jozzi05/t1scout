import type { i18n as I18nInstance } from 'i18next';
import type { ReactNode } from 'react';
import { I18nProvider } from 'react-aria-components';
import { I18nextProvider, useTranslation } from 'react-i18next';

import { ToastProvider } from '../components/Toast/Toast';

export interface AppProvidersProps {
  i18n: I18nInstance;
  children: ReactNode;
}

function LocaleBridge({ children }: { children: ReactNode }) {
  const { i18n } = useTranslation();
  const locale = i18n.resolvedLanguage ?? i18n.language;
  return <I18nProvider locale={locale}>{children}</I18nProvider>;
}

/**
 * Root providers shared by `main.tsx` and `renderWithProviders`. Keeps React Aria's locale in sync
 * with i18next so number formatting and validation follow the active language.
 */
export function AppProviders({ i18n, children }: AppProvidersProps) {
  return (
    <I18nextProvider i18n={i18n}>
      <LocaleBridge>
        <ToastProvider>{children}</ToastProvider>
      </LocaleBridge>
    </I18nextProvider>
  );
}
