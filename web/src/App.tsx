import { useTranslation } from 'react-i18next';

/** Placeholder root. Replaced by the router and real pages once the component catalog exists. */
export function App() {
  const { t } = useTranslation();
  return (
    <main
      data-testid="app"
      className="grid min-h-dvh place-content-center gap-2 bg-surface p-6 text-center font-body text-on-surface"
    >
      <h1 data-testid="app-heading" className="font-heading text-3xl font-semibold text-primary">
        {t('app.name')}
      </h1>
      <p data-testid="app-tagline" className="text-lg text-muted">
        {t('app.tagline')}
      </p>
    </main>
  );
}
