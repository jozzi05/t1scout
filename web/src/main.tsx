import './styles.css';

import { lazy, StrictMode, Suspense } from 'react';
import { createRoot } from 'react-dom/client';
import { I18nextProvider } from 'react-i18next';

import { App } from './App';
import { createI18n, syncDocumentLanguage } from './i18n';

const CatalogPage = import.meta.env.DEV ? lazy(() => import('./catalog/CatalogPage')) : null;
const isCatalogPath =
  window.location.pathname === '/dev/components' || window.location.pathname === '/dev/components/';

const root = document.getElementById('root');
if (!root) throw new Error('#root element missing from index.html');

const i18n = createI18n();
syncDocumentLanguage(i18n);

createRoot(root).render(
  <StrictMode>
    <I18nextProvider i18n={i18n}>
      {CatalogPage && isCatalogPath ? (
        <Suspense fallback={null}>
          <CatalogPage />
        </Suspense>
      ) : (
        <App />
      )}
    </I18nextProvider>
  </StrictMode>,
);
