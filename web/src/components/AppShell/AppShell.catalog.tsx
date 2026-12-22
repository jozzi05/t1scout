// Catalog entries export data rather than components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { useState } from 'react';
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
import type { ColorSchemePreference } from '../../theme/colorScheme';
import { Heading } from '../Heading/Heading';
import { Text } from '../Text/Text';
import { AppShell } from './AppShell';

function AppShellDemo({
  initialScheme = 'system',
  noCurrent = false,
}: {
  initialScheme?: ColorSchemePreference;
  noCurrent?: boolean;
}) {
  const { t } = useTranslation();
  const [scheme, setScheme] = useState(initialScheme);
  const dashboard = {
    id: 'dashboard',
    label: t('catalog.sample.linkNavDashboard'),
    href: '#dashboard',
  };
  const navItems = [
    dashboard,
    { id: 'reports', label: t('catalog.sample.linkNavReports'), href: '#reports' },
    { id: 'treatments', label: t('catalog.sample.navTreatments'), href: '#treatments' },
    { id: 'settings', label: t('catalog.sample.linkNavSettings'), href: '#settings' },
  ];
  return (
    <AppShell
      navItems={navItems}
      {...(!noCurrent && { currentNavId: dashboard.id })}
      colorScheme={scheme}
      onColorSchemeChange={setScheme}
    >
      <Heading level={1}>{dashboard.label}</Heading>
      <Text>{t('catalog.sample.shellPageBody')}</Text>
    </AppShell>
  );
}

export default {
  name: 'AppShell',
  states: [
    { id: 'system', fullPage: true, render: () => <AppShellDemo /> },
    { id: 'light', fullPage: true, render: () => <AppShellDemo initialScheme="light" /> },
    { id: 'dark', fullPage: true, render: () => <AppShellDemo initialScheme="dark" /> },
    { id: 'no-current', fullPage: true, render: () => <AppShellDemo noCurrent /> },
  ],
} satisfies CatalogEntry;
