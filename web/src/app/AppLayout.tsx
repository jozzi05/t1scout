import { Outlet, useRouter, useRouterState } from '@tanstack/react-router';
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { RouterProvider } from 'react-aria-components';
import { useTranslation } from 'react-i18next';

import { Alert } from '../components/Alert/Alert';
import { AppShell, type AppShellNavItem } from '../components/AppShell/AppShell';
import { useColorScheme } from '../theme/colorScheme';
import {
  HOME_LINK,
  REPORTS_LINK,
  SETTINGS_LINK,
  TREATMENTS_LINK,
  type NavId,
  type PageTitleKey,
} from './links';
import { RouteErrorContext } from './routeErrorContext';
import { useOnline } from './useOnline';
import { useServerStatus } from './useServerStatus';

type DocumentTitleKey = PageTitleKey | 'notFound.title' | 'routeError.title';

const useHref = (href: string) => href;

/**
 * Root layout route: bridges React Aria's `RouterProvider` to TanStack Router, keeps
 * `document.title` in sync with the active route and language, and moves focus to `#main-content`
 * after client-side route transitions.
 */
export function AppLayout() {
  const { t, i18n } = useTranslation();
  const [scheme, setScheme] = useColorScheme();
  const [hasRouteError, setHasRouteError] = useState(false);
  const online = useOnline();
  const server = useServerStatus();
  const router = useRouter();

  const navigate = useCallback(
    (href: string) => {
      if (href.startsWith('#')) {
        document.getElementById(href.slice(1))?.focus();
        return;
      }
      void router.navigate({ href });
    },
    [router],
  );

  const currentNavId = useRouterState({
    select: (state): NavId | undefined => {
      for (let index = state.matches.length - 1; index >= 0; index -= 1) {
        const navId = state.matches[index]?.staticData.navId;
        if (navId !== undefined) {
          return navId;
        }
      }
      return undefined;
    },
  });

  const activeTitleKey = useRouterState({
    select: (state): DocumentTitleKey => {
      for (let index = state.matches.length - 1; index >= 0; index -= 1) {
        const titleKey = state.matches[index]?.staticData.titleKey;
        if (titleKey !== undefined) {
          return titleKey;
        }
      }
      return 'notFound.title';
    },
  });

  const documentTitleKey: DocumentTitleKey = hasRouteError ? 'routeError.title' : activeTitleKey;

  const resolvedPathname = useRouterState({
    select: (state) => state.resolvedLocation?.pathname,
  });

  useLayoutEffect(() => {
    document.title = t('pages.documentTitle', {
      title: t(documentTitleKey),
      app: t('app.name'),
    });
  }, [documentTitleKey, i18n.resolvedLanguage, t]);

  const previousPathname = useRef<string | undefined>(resolvedPathname);
  useEffect(() => {
    if (resolvedPathname === undefined) {
      return;
    }
    if (previousPathname.current === undefined) {
      previousPathname.current = resolvedPathname;
      return;
    }
    if (previousPathname.current === resolvedPathname) {
      return;
    }
    previousPathname.current = resolvedPathname;
    const frameId = requestAnimationFrame(() => {
      document.getElementById('main-content')?.focus();
    });
    return () => {
      cancelAnimationFrame(frameId);
    };
  }, [resolvedPathname]);

  // Device offline first: the server check does not run then, so only the device can be the cause.
  let status: ReactNode;
  if (!online) {
    status = (
      <Alert tone="warning" data-testid="offline-alert" title={t('offline.title')}>
        {t('offline.body')}
      </Alert>
    );
  } else if (!server.reachable) {
    status = (
      <Alert
        tone="warning"
        data-testid="server-unreachable-alert"
        title={t('serverUnreachable.title')}
      >
        {server.lastAnsweredAt === undefined
          ? t('serverUnreachable.body')
          : t('serverUnreachable.bodySince', { time: server.lastAnsweredAt })}
      </Alert>
    );
  }

  const navItems: AppShellNavItem[] = [
    { id: 'dashboard', label: t('nav.dashboard'), href: HOME_LINK.to },
    { id: 'treatments', label: t('nav.treatments'), href: TREATMENTS_LINK.to },
    { id: 'reports', label: t('nav.reports'), href: REPORTS_LINK.to },
    { id: 'settings', label: t('nav.settings'), href: SETTINGS_LINK.to },
  ];

  return (
    <RouterProvider navigate={navigate} useHref={useHref}>
      <RouteErrorContext value={setHasRouteError}>
        <div data-testid="app">
          <AppShell
            navItems={navItems}
            {...(currentNavId !== undefined && { currentNavId })}
            colorScheme={scheme}
            onColorSchemeChange={setScheme}
            {...(status !== undefined && { status })}
          >
            <Outlet />
          </AppShell>
        </div>
      </RouteErrorContext>
    </RouterProvider>
  );
}
