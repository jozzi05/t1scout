// The design directions of docs/design/README.md as themes of the development catalog. Only the lazily loaded
// catalog modules (CatalogPage, CatalogStatePreview, the prototypes and their specs) import this file, so the
// candidate themes in directions.css and the example theme never reach a production build.
import './directions.css';
import './example-theme.css';

import { useEffect, useState } from 'react';

/**
 * `calm` is the default theme (the `@theme` block of styles.css); `signal` and `warm` are blocks in directions.css,
 * `example` and `round-buttons` (which only rounds every button) in example-theme.css.
 */
export const CATALOG_THEMES = ['calm', 'signal', 'warm', 'example', 'round-buttons'] as const;
export type CatalogTheme = (typeof CATALOG_THEMES)[number];
export const DEFAULT_CATALOG_THEME: CatalogTheme = 'calm';

const THEME_PARAM = 'theme';

/** The direction named by `?theme=` in a URL search string; the default when it is missing or unknown. */
export function parseCatalogTheme(search: string): CatalogTheme {
  const value = new URLSearchParams(search).get(THEME_PARAM);
  return CATALOG_THEMES.find((theme) => theme === value) ?? DEFAULT_CATALOG_THEME;
}

/** `path` carrying the direction as `?theme=`; the default direction adds nothing. */
export function withCatalogTheme(path: string, theme: CatalogTheme): string {
  return theme === DEFAULT_CATALOG_THEME ? path : `${path}?${THEME_PARAM}=${theme}`;
}

/** Selects the direction for the whole document, so portalled overlays and charts follow it. */
export function applyCatalogTheme(theme: CatalogTheme) {
  const { dataset } = document.documentElement;
  if (theme === DEFAULT_CATALOG_THEME) delete dataset.theme;
  else dataset.theme = theme;
}

/**
 * The catalog's direction: read from `?theme=` once, applied to `<html>` as `data-theme`, and written back to
 * the address (history replace) when it changes, so a reload or a shared link keeps it.
 */
export function useCatalogTheme() {
  const [theme, setTheme] = useState(() => parseCatalogTheme(window.location.search));

  useEffect(() => {
    applyCatalogTheme(theme);
    const url = new URL(window.location.href);
    if (theme === DEFAULT_CATALOG_THEME) url.searchParams.delete(THEME_PARAM);
    else url.searchParams.set(THEME_PARAM, theme);
    window.history.replaceState(window.history.state, '', url);
  }, [theme]);

  return [theme, setTheme] as const;
}
