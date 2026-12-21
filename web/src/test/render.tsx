import type { ReactNode } from 'react';
import { I18nextProvider } from 'react-i18next';
import { onTestFinished } from 'vitest';
import { page } from 'vitest/browser';
import { render } from 'vitest-browser-react';

import { createI18n, syncDocumentLanguage } from '../i18n';

const english = createI18n('en');

/**
 * The English text for a translation key, e.g. `en('app.tagline')`. Specs take expected text from here
 * instead of hard-coding it, so editing a translation never breaks a test. Keys are type-checked.
 */
export const en: typeof english.t = english.t.bind(english);

/**
 * Renders `ui` the way the app does: inside its providers (i18n today; router and query client when they
 * arrive), in English, with `<html lang>` following the language. UI tests render in English only; the
 * other languages are covered by the checks on the translation files (src/i18n/locales.test.ts).
 */
export async function renderWithProviders(ui: ReactNode) {
  const i18n = createI18n('en');
  onTestFinished(syncDocumentLanguage(i18n));
  const screen = await render(<I18nextProvider i18n={i18n}>{ui}</I18nextProvider>);
  return {
    ...screen,
    rerender: (next: ReactNode) =>
      screen.rerender(<I18nextProvider i18n={i18n}>{next}</I18nextProvider>),
    i18n,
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
