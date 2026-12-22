import type { QueryClient } from '@tanstack/react-query';
import type { ReactNode } from 'react';
import { onTestFinished } from 'vitest';
import { page } from 'vitest/browser';
import { render } from 'vitest-browser-react';

import type { ApiClient } from '../api/client';
import { createQueryClient } from '../api/queryClient';
import { AppProviders } from '../app/AppProviders';
import { createI18n, syncDocumentLanguage } from '../i18n';
import { createMockApiClient } from './api';

const english = createI18n('en');

/**
 * The English text for a translation key, e.g. `en('app.tagline')`. Specs take expected text from here
 * instead of hard-coding it, so editing a translation never breaks a test. Keys are type-checked.
 */
export const en: typeof english.t = english.t.bind(english);

export interface RenderWithProvidersOptions {
  apiClient?: ApiClient;
  queryClient?: QueryClient;
}

/**
 * Renders `ui` the way the app does: inside `AppProviders` (i18next, React Aria locale, API client
 * and TanStack Query client; router when it arrives), in English, with `<html lang>` following the
 * language. Defaults to `createMockApiClient({})` and `createQueryClient({ retry: false })`.
 * UI tests render in English only except for locale-plumbing tests; the other languages are covered
 * by the checks on the translation files (src/i18n/locales.test.ts).
 */
export async function renderWithProviders(ui: ReactNode, options?: RenderWithProvidersOptions) {
  const i18n = createI18n('en');
  const apiClient = options?.apiClient ?? createMockApiClient({});
  const queryClient = options?.queryClient ?? createQueryClient({ retry: false });
  onTestFinished(syncDocumentLanguage(i18n));
  const screen = await render(
    <AppProviders i18n={i18n} apiClient={apiClient} queryClient={queryClient}>
      {ui}
    </AppProviders>,
  );
  return {
    ...screen,
    rerender: (next: ReactNode) =>
      screen.rerender(
        <AppProviders i18n={i18n} apiClient={apiClient} queryClient={queryClient}>
          {next}
        </AppProviders>,
      ),
    i18n,
    apiClient,
    queryClient,
  };
}

/**
 * Saves a screenshot of the page for reviewing the change (test-results/screenshots/, not committed, never
 * compared). Waits for web fonts first so the picture shows the real typography.
 */
export async function screenshot() {
  await document.fonts.ready;
  await page.screenshot();
}
