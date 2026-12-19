import 'i18next';

import type en from './locales/en.json';

// Typed keys: `t('app.tagline')` is checked at compile time against the English resource.
declare module 'i18next' {
  interface CustomTypeOptions {
    resources: { translation: typeof en };
  }
}
