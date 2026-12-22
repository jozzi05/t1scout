export const CATALOG_PATH = '/dev/components';

export type CatalogRoute =
  { kind: 'index' } | { kind: 'preview'; entrySlug: string; stateId: string };

const PREVIEW_PATH_PATTERN =
  /^\/dev\/components\/([a-z0-9]+(?:-[a-z0-9]+)*)\/([a-z0-9]+(?:-[a-z0-9]+)*)\/?$/;

/**
 * Matches dev-only catalog routes against a URL pathname.
 * Returns `null` for any path that is not the catalog index or a well-formed kebab-case preview path.
 */
export function matchCatalogRoute(pathname: string): CatalogRoute | null {
  if (pathname === CATALOG_PATH || pathname === `${CATALOG_PATH}/`) {
    return { kind: 'index' };
  }

  const match = PREVIEW_PATH_PATTERN.exec(pathname);
  const entrySlug = match?.[1];
  const stateId = match?.[2];
  if (!entrySlug || !stateId) {
    return null;
  }

  return { kind: 'preview', entrySlug, stateId };
}
