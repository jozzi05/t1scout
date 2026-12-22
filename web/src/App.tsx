import { useTranslation } from 'react-i18next';

import { Heading } from './components/Heading/Heading';
import { Text } from './components/Text/Text';

/** Placeholder root. Replaced by the router and real pages once catalog components exist. */
export function App() {
  const { t } = useTranslation();
  return (
    <main
      data-testid="app"
      className="grid min-h-dvh place-content-center gap-2 bg-surface p-6 text-center font-body text-on-surface"
    >
      <Heading level={1} data-testid="app-heading">
        {t('app.name')}
      </Heading>
      <Text variant="muted" data-testid="app-tagline">
        {t('app.tagline')}
      </Text>
    </main>
  );
}
