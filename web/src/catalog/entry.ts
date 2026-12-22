import type { ReactNode } from 'react';
import { CATALOG_PATH } from './route';

/** A single state or variant of a component shown on the dev-only catalog page. */
export interface CatalogState {
  /** Kebab-case identifier (e.g. `default`, `disabled`, `high-value`), not translated. */
  id: string;
  /** Renders the component in this state. */
  render: () => ReactNode;
  /** When true, the catalog lists a link to the full-page preview instead of rendering inline. */
  fullPage?: true;
}

/**
 * Default export of `src/components/<Name>/<Name>.catalog.tsx`.
 * Collected automatically by `src/catalog/entries.ts` in development builds.
 */
export interface CatalogEntry {
  /** Component identifier matching the `<Name>` folder (e.g. `Button`, `TimeInRange`), not translated. */
  name: string;
  states: readonly CatalogState[];
}

/** Converts a component identifier such as `TimeInRange` to kebab-case (`time-in-range`). */
export function toKebabCase(name: string): string {
  return name
    .replace(/([a-z0-9])([A-Z])/g, '$1-$2')
    .replace(/([A-Z]+)([A-Z][a-z])/g, '$1-$2')
    .toLowerCase();
}

/** Returns the dev-only preview path for a component state (e.g. `/dev/components/time-in-range/with-nav`). */
export function catalogStatePreviewPath(entryName: string, stateId: string): string {
  return `${CATALOG_PATH}/${toKebabCase(entryName)}/${stateId}`;
}
