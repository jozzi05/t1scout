import { catalogStatePreviewPath } from '../entry';
import { parseCatalogTheme, withCatalogTheme } from '../theme';

export type PrototypeNavId = 'dashboard' | 'treatments' | 'reports' | 'settings';

const ENTRY_NAMES: Record<PrototypeNavId, string> = {
  dashboard: 'GlucoseScreen',
  treatments: 'TreatmentsScreen',
  reports: 'ReportScreen',
  settings: 'SettingsScreen',
};

/**
 * The address of a prototype's default state in the catalog, keeping the design direction of the current
 * address (`?theme=`). Only reads the direction: CatalogStatePreview applies it to the document.
 */
export function prototypeHref(navId: PrototypeNavId): string {
  return withCatalogTheme(
    catalogStatePreviewPath(ENTRY_NAMES[navId], 'default'),
    parseCatalogTheme(window.location.search),
  );
}
