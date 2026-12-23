import './styles.css';

import { lazy, StrictMode, Suspense } from 'react';
import { createRoot } from 'react-dom/client';

import { App } from './App';
import { AppProviders } from './app/AppProviders';
import { registerServiceWorker } from './app/registerServiceWorker';
import { matchCatalogRoute } from './catalog/route';
import { createI18n, syncDocumentLanguage } from './i18n';

const CatalogPage = import.meta.env.DEV ? lazy(() => import('./catalog/CatalogPage')) : null;
const CatalogStatePreview = import.meta.env.DEV
  ? lazy(() => import('./catalog/CatalogStatePreview'))
  : null;
const catalogRoute = import.meta.env.DEV ? matchCatalogRoute(window.location.pathname) : null;

const root = document.getElementById('root');
if (!root) throw new Error('#root element missing from index.html');

const i18n = createI18n();
syncDocumentLanguage(i18n);

function renderRoot() {
  if (catalogRoute?.kind === 'index' && CatalogPage) {
    return (
      <Suspense fallback={null}>
        <CatalogPage />
      </Suspense>
    );
  }
  if (catalogRoute?.kind === 'preview' && CatalogStatePreview) {
    return (
      <Suspense fallback={null}>
        <CatalogStatePreview entrySlug={catalogRoute.entrySlug} stateId={catalogRoute.stateId} />
      </Suspense>
    );
  }
  return <App />;
}

createRoot(root).render(
  <StrictMode>
    <AppProviders i18n={i18n}>{renderRoot()}</AppProviders>
  </StrictMode>,
);

registerServiceWorker();
