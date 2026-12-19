import i18next from 'i18next';
import { initReactI18next } from 'react-i18next';

import en from './locales/en.json';
import pl from './locales/pl.json';

export const resources = { en: { translation: en }, pl: { translation: pl } } as const;
export type Language = keyof typeof resources;
export const languages = Object.keys(resources) as Language[];

/** Creates and initialises an i18next instance. Tests pass `lng` to render a specific language. */
export function createI18n(lng: Language = 'en') {
  const instance = i18next.createInstance();
  void instance.use(initReactI18next).init({
    resources,
    lng,
    fallbackLng: 'en',
    supportedLngs: languages,
    interpolation: { escapeValue: false }, // React already escapes
    initAsync: false,
  });
  return instance;
}
