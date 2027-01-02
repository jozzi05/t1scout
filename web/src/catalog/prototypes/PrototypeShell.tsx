import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';

import { AppShell } from '../../components/AppShell/AppShell';
import { Heading } from '../../components/Heading/Heading';
import { useColorScheme } from '../../theme/colorScheme';
import { prototypeHref, type PrototypeNavId } from './prototypeHref';

export interface PrototypeShellProps {
  current: PrototypeNavId;
  /** The page title (`h1`). */
  title: string;
  /** Shown next to the title: the screen's main action. */
  action?: ReactNode;
  children: ReactNode;
}

/**
 * Frame of every design prototype: the catalog `AppShell` with navigation between the four prototypes, the
 * page title and the screen's main action. The light/dark choice in the shell switches the whole document.
 */
export function PrototypeShell({ current, title, action, children }: PrototypeShellProps) {
  const { t } = useTranslation();
  const [scheme, setScheme] = useColorScheme();
  const navItems = [
    { id: 'dashboard', label: t('nav.dashboard'), href: prototypeHref('dashboard') },
    { id: 'treatments', label: t('nav.treatments'), href: prototypeHref('treatments') },
    { id: 'reports', label: t('nav.reports'), href: prototypeHref('reports') },
    { id: 'settings', label: t('nav.settings'), href: prototypeHref('settings') },
  ];

  return (
    <div data-testid="prototype-screen">
      <AppShell
        navItems={navItems}
        currentNavId={current}
        colorScheme={scheme}
        onColorSchemeChange={setScheme}
      >
        <div className="flex flex-col gap-4">
          <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2">
            {/* `section` size: the page title must not compete with the glucose value (`text-3xl`). */}
            <Heading level={1} size="section" data-testid="prototype-title">
              {title}
            </Heading>
            {action}
          </div>
          {children}
        </div>
      </AppShell>
    </div>
  );
}
