import type { QueryClient } from '@tanstack/react-query';
import { createMemoryHistory } from '@tanstack/react-router';
import type { ReactNode } from 'react';
import { inject, onTestFinished } from 'vitest';
import { page, server } from 'vitest/browser';
import { render } from 'vitest-browser-react';

import type { ApiClient } from '../api/client';
import { createQueryClient } from '../api/queryClient';
import { App } from '../App';
import { AppProviders } from '../app/AppProviders';
import { createAppRouter, type PageImporters } from '../app/router';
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
 * Renders `ui` inside `AppProviders` (i18next, React Aria locale, API client and TanStack Query
 * client), in English, with `<html lang>` following the language. Defaults to
 * `createMockApiClient({})` and `createQueryClient({ retry: false })`.
 * For router and full-page specs, use `renderApp` instead so components stay decoupled from the
 * router. UI tests render in English only except for locale-plumbing tests; the other languages
 * are covered by the checks on the translation files (`src/i18n/locales.test.ts`).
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

export interface RenderAppOptions extends RenderWithProvidersOptions {
  initialPath?: string;
  pendingMs?: number;
  importers?: PageImporters;
  onRenderRetry?: () => void;
}

/**
 * Renders the full `App` with an isolated memory-history TanStack Router instance starting at
 * `initialPath` (default `'/'`), inside `AppProviders`. The default mocked API client answers `GET /healthz`
 * with 200 (the layout's server check); a spec passing its own `apiClient` mocks `/healthz` too.
 */
export async function renderApp(options: RenderAppOptions = {}) {
  const previousTitle = document.title;
  onTestFinished(() => {
    document.title = previousTitle;
  });
  const history = createMemoryHistory({
    initialEntries: [options.initialPath ?? '/'],
  });
  const router = createAppRouter({
    history,
    ...(options.pendingMs !== undefined && { pendingMs: options.pendingMs }),
    ...(options.importers !== undefined && { importers: options.importers }),
    ...(options.onRenderRetry !== undefined && { onRenderRetry: options.onRenderRetry }),
  });
  // AppLayout checks `/healthz` (useServerStatus); by default the server answers.
  const apiClient =
    options.apiClient ??
    createMockApiClient({ '/healthz': { get: () => ({ status: 200, body: { status: 'ok' } }) } });
  const screen = await renderWithProviders(<App router={router} />, { ...options, apiClient });
  return {
    ...screen,
    router,
    history,
  };
}

/**
 * Saves a screenshot of the page for showing a UI change in its pull request (test-results/screenshots/, not
 * committed, never compared). Does nothing unless screenshots are on (`mise run screenshots:web [spec…]`), and
 * nothing when the window is not as wide as its setup, so a picture under phone-dark/ is always phone-sized
 * (a test that sets a desktop window is pictured only under desktop-light/). Call it only for states a pull
 * request has to show, once per state. Waits for web fonts first so the picture shows the real typography.
 * The test frame paints only its viewport, so a taller page is captured by growing the viewport to the page
 * height for the shot (same width) and restoring it afterwards. `viewportOnly` captures just what is on
 * screen without resizing, for a state a resize would undo (a hover tooltip, which the re-laid-out chart
 * closes).
 */
export async function screenshot({ viewportOnly = false }: { viewportOnly?: boolean } = {}) {
  if (!inject('screenshots') || window.innerWidth !== server.config.browser.viewport.width) return;
  await document.fonts.ready;
  const { innerWidth: width, innerHeight: height } = window;
  const pageHeight = document.documentElement.scrollHeight;
  if (viewportOnly || pageHeight <= height) {
    await page.screenshot();
    return;
  }
  await page.viewport(width, pageHeight);
  try {
    await page.screenshot();
  } finally {
    await page.viewport(width, height);
  }
}
