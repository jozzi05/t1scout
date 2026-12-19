import { useTranslation } from 'react-i18next';

/** Placeholder root. Replaced by the router and real pages once the component catalog exists. */
export function App() {
  const { t } = useTranslation();
  return (
    <main className="bg-surface text-fg grid min-h-screen place-content-center gap-2 p-6 text-center">
      <h1 className="text-accent text-4xl font-semibold">{t('app.name')}</h1>
      <p className="text-fg-muted text-lg">{t('app.tagline')}</p>
    </main>
  );
}
