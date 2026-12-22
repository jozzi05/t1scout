import {
  createRootRoute,
  createRoute,
  createRouter,
  lazyRouteComponent,
  useRouter,
  type ErrorComponentProps,
  type RouterHistory,
} from '@tanstack/react-router';
import { useLayoutEffect, type ComponentType } from 'react';

import { NotFoundPage } from '../pages/NotFoundPage';
import { RouteErrorFallback } from '../pages/RouteErrorFallback';
import { RoutePendingFallback } from '../pages/RoutePendingFallback';
import { AppLayout } from './AppLayout';
import { isChunkLoadError } from './isChunkLoadError';
import type { NavId, PageTitleKey } from './links';
import { useSetRouteError } from './routeErrorContext';

export type PageImporter = () => Promise<{ default: ComponentType }>;

export interface PageImporters {
  dashboard?: PageImporter;
  treatments?: PageImporter;
  reports?: PageImporter;
  settings?: PageImporter;
}

export interface CreateAppRouterOptions {
  history?: RouterHistory;
  pendingMs?: number;
  importers?: PageImporters;
  onRenderRetry?: () => void;
}

const defaultImporters: Required<PageImporters> = {
  dashboard: () => import('../pages/DashboardPage'),
  treatments: () => import('../pages/TreatmentsPage'),
  reports: () => import('../pages/ReportsPage'),
  settings: () => import('../pages/SettingsPage'),
};

function createRouteErrorAdapter(onRenderRetry?: () => void) {
  return function RouteErrorAdapter({ error, reset }: ErrorComponentProps) {
    const router = useRouter();
    const setRouteError = useSetRouteError();

    useLayoutEffect(() => {
      setRouteError(true);
      return () => {
        setRouteError(false);
      };
    }, [setRouteError]);

    return (
      <RouteErrorFallback
        isChunkError={isChunkLoadError(error)}
        onReload={() => {
          window.location.reload();
        }}
        onRetry={
          onRenderRetry ??
          (() => {
            void router.invalidate();
            reset();
          })
        }
      />
    );
  };
}

/** Creates an isolated TanStack Router instance with code-split routes. */
export function createAppRouter(options: CreateAppRouterOptions = {}) {
  const importers: Required<PageImporters> = {
    ...defaultImporters,
    ...options.importers,
  };

  const rootRoute = createRootRoute({
    component: AppLayout,
    notFoundComponent: NotFoundPage,
  });

  const dashboardRoute = createRoute({
    getParentRoute: () => rootRoute,
    path: '/',
    staticData: {
      navId: 'dashboard',
      titleKey: 'pages.dashboard.title',
    },
    component: lazyRouteComponent(importers.dashboard),
  });

  const treatmentsRoute = createRoute({
    getParentRoute: () => rootRoute,
    path: '/treatments',
    staticData: {
      navId: 'treatments',
      titleKey: 'pages.treatments.title',
    },
    component: lazyRouteComponent(importers.treatments),
  });

  const reportsRoute = createRoute({
    getParentRoute: () => rootRoute,
    path: '/reports',
    staticData: {
      navId: 'reports',
      titleKey: 'pages.reports.title',
    },
    component: lazyRouteComponent(importers.reports),
  });

  const settingsRoute = createRoute({
    getParentRoute: () => rootRoute,
    path: '/settings',
    staticData: {
      navId: 'settings',
      titleKey: 'pages.settings.title',
    },
    component: lazyRouteComponent(importers.settings),
  });

  const notFoundRoute = createRoute({
    getParentRoute: () => rootRoute,
    path: '$',
    staticData: {
      titleKey: 'notFound.title',
    },
    component: NotFoundPage,
  });

  const routeTree = rootRoute.addChildren([
    dashboardRoute,
    treatmentsRoute,
    reportsRoute,
    settingsRoute,
    notFoundRoute,
  ]);

  return createRouter({
    routeTree,
    ...(options.history !== undefined && { history: options.history }),
    defaultNotFoundComponent: NotFoundPage,
    defaultPendingComponent: RoutePendingFallback,
    defaultPendingMs: options.pendingMs ?? 150,
    defaultPendingMinMs: 0,
    defaultErrorComponent: createRouteErrorAdapter(options.onRenderRetry),
  });
}

export type AppRouter = ReturnType<typeof createAppRouter>;

declare module '@tanstack/react-router' {
  interface Register {
    router: ReturnType<typeof createAppRouter>;
  }
  interface StaticDataRouteOption {
    navId?: NavId;
    titleKey?: PageTitleKey | 'notFound.title';
  }
}
