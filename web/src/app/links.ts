import { linkOptions } from '@tanstack/react-router';

export type NavId = 'dashboard' | 'treatments' | 'reports' | 'settings';

export type PageTitleKey =
  | 'pages.dashboard.title'
  | 'pages.treatments.title'
  | 'pages.reports.title'
  | 'pages.settings.title';

export const HOME_LINK = linkOptions({ to: '/' });
export const TREATMENTS_LINK = linkOptions({ to: '/treatments' });
export const REPORTS_LINK = linkOptions({ to: '/reports' });
export const SETTINGS_LINK = linkOptions({ to: '/settings' });
