import { QueryClientProvider, type QueryClient } from '@tanstack/react-query';
import type { i18n as I18nInstance } from 'i18next';
import { useState, type ReactNode } from 'react';
import { I18nProvider } from 'react-aria-components';
import { I18nextProvider, useTranslation } from 'react-i18next';

import { ApiClientProvider, createApiClient, type ApiClient } from '../api/client';
import { createQueryClient } from '../api/queryClient';
import { ToastProvider } from '../components/Toast/Toast';

export interface AppProvidersProps {
  i18n: I18nInstance;
  /** Read once on mount; later prop changes are ignored. */
  apiClient?: ApiClient;
  /** Read once on mount; later prop changes are ignored. */
  queryClient?: QueryClient;
  children: ReactNode;
}

function LocaleBridge({ children }: { children: ReactNode }) {
  const { i18n } = useTranslation();
  const locale = i18n.resolvedLanguage ?? i18n.language;
  return <I18nProvider locale={locale}>{children}</I18nProvider>;
}

/**
 * Root providers shared by `main.tsx` and `renderWithProviders`. Keeps React Aria's locale in sync
 * with i18next so number formatting and validation follow the active language, and provides per-mount
 * API and TanStack Query clients.
 */
export function AppProviders({ i18n, apiClient, queryClient, children }: AppProvidersProps) {
  const [resolvedApiClient] = useState(() => apiClient ?? createApiClient());
  const [resolvedQueryClient] = useState(() => queryClient ?? createQueryClient());

  return (
    <I18nextProvider i18n={i18n}>
      <LocaleBridge>
        <ApiClientProvider client={resolvedApiClient}>
          <QueryClientProvider client={resolvedQueryClient}>
            <ToastProvider>{children}</ToastProvider>
          </QueryClientProvider>
        </ApiClientProvider>
      </LocaleBridge>
    </I18nextProvider>
  );
}
