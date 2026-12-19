import i18next, { type i18n } from 'i18next';

import en from './locales/en.json';
import pl from './locales/pl.json';

export const resources = { en: { translation: en }, pl: { translation: pl } } as const;
export type Language = keyof typeof resources;
export const languages = Object.keys(resources) as Language[];

/**
 * Creates and initialises an i18next instance. Tests pass `lng` to render a specific language.
 *
 * The instance is handed to React through `<I18nextProvider>` only. `initReactI18next` is deliberately not
 * used: it registers the instance as a process-wide global, so a component rendered without a provider
 * would silently pick up whichever instance was created last (in tests: another test's language).
 */
export function createI18n(lng: Language = 'en') {
  const instance = i18next.createInstance();
  void instance.init({
    resources,
    lng,
    fallbackLng: 'en',
    supportedLngs: languages,
    interpolation: { escapeValue: false }, // React already escapes
    initAsync: false,
  });
  return instance;
}

/**
 * Keeps `<html lang>` equal to the active language, so screen readers pronounce text correctly and the
 * browser picks the right hyphenation and fonts. Returns a function that stops the sync.
 */
export function syncDocumentLanguage(instance: i18n, root: HTMLElement = document.documentElement) {
  const apply = (lng: string) => {
    root.lang = lng;
  };
  apply(instance.resolvedLanguage ?? instance.language);
  instance.on('languageChanged', apply);
  return () => {
    instance.off('languageChanged', apply);
  };
}
