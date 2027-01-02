import type { CatalogEntry } from './entry';

// Components (src/components/<Name>/) and the design prototypes (src/catalog/prototypes/<Name>/).
const CATALOG_PATH_PATTERN = /\/(?:components|prototypes)\/([^/]+)\/\1\.catalog\.tsx$/;
const STATE_ID_PATTERN = /^[a-z0-9]+(-[a-z0-9]+)*$/;

/**
 * Validates and sorts catalog entry modules discovered via `import.meta.glob`.
 * Throws with the offending file path if an entry violates the catalog contract.
 */
export function collectEntries(modules: Record<string, CatalogEntry>): CatalogEntry[] {
  const collected: CatalogEntry[] = [];

  for (const [filePath, entry] of Object.entries(modules)) {
    const match = CATALOG_PATH_PATTERN.exec(filePath);
    const folderName = match?.[1];
    if (!folderName) {
      throw new Error(
        `Invalid catalog entry path "${filePath}": expected src/components/<Name>/<Name>.catalog.tsx or src/catalog/prototypes/<Name>/<Name>.catalog.tsx`,
      );
    }

    if (entry.name !== folderName) {
      throw new Error(
        `Catalog entry "${filePath}" has name "${entry.name}" which does not match folder "${folderName}"`,
      );
    }

    const seenStateIds = new Set<string>();
    for (const state of entry.states) {
      if (!STATE_ID_PATTERN.test(state.id)) {
        throw new Error(
          `Catalog entry "${filePath}" has invalid state id "${state.id}": expected kebab-case matching ${String(STATE_ID_PATTERN)}`,
        );
      }
      if (seenStateIds.has(state.id)) {
        throw new Error(`Catalog entry "${filePath}" has duplicate state id "${state.id}"`);
      }
      seenStateIds.add(state.id);
    }

    collected.push(entry);
  }

  return collected.sort((a, b) => a.name.localeCompare(b.name, 'en'));
}

const catalogModules = import.meta.glob<CatalogEntry>('../components/*/*.catalog.tsx', {
  eager: true,
  import: 'default',
});

/** Design prototypes: screens assembled from catalog components (docs/design/README.md). */
const prototypeModules = import.meta.glob<CatalogEntry>('./prototypes/*/*.catalog.tsx', {
  eager: true,
  import: 'default',
});

export const entries: CatalogEntry[] = collectEntries({ ...catalogModules, ...prototypeModules });
