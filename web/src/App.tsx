import { useTranslation } from 'react-i18next';

import { AppShell } from './components/AppShell/AppShell';
import { Heading } from './components/Heading/Heading';
import { Text } from './components/Text/Text';
import { useColorScheme } from './theme/colorScheme';

/** The router will supply the current page and its navigation id. */
export function App() {
  const { t } = useTranslation();
  const [scheme, setScheme] = useColorScheme();
  const home = { id: 'home', label: t('nav.home'), href: '/' };
  return (
    <div data-testid="app">
      <AppShell
        navItems={[home]}
        currentNavId={home.id}
        colorScheme={scheme}
        onColorSchemeChange={setScheme}
      >
        <Heading level={1} data-testid="app-heading">
          {t('app.name')}
        </Heading>
        <Text variant="muted" data-testid="app-tagline">
          {t('app.tagline')}
        </Text>
      </AppShell>
    </div>
  );
}
