// Client route matcher mirroring `resolve()` in crates/t1scout/src/ui.rs.
// Imported by web/pwa/sw.js. Kept in sync with Rust by web/pwa/sw.test.js.
// Intended differences from Rust:
// - `HASHED_ASSETS_DIR` omits the trailing slash (Rust stores `"assets/"`).
// - No embedded-file check; safe because `matchFetch()` checks the precache set first.

/** First path segments that belong to the server, never to the UI. */
export const RESERVED_PREFIXES = ['api', 'pebble', 'socket.io', 'healthz'];

/** Longest path the UI answers (`MAX_PATH_LEN` in crates/t1scout/src/ui.rs). */
export const MAX_PATH_LEN = 1024;

/** Vite's output directory for content-hashed files (`HASHED_ASSETS_DIR` in crates/t1scout/src/ui.rs). */
export const HASHED_ASSETS_DIR = 'assets';

function asciiLower(value) {
  return value.replace(/[A-Z]/g, (char) => char.toLowerCase());
}

/**
 * Returns `true` when `pathname` is a client route that the server falls back to `index.html` for
 * (assuming no embedded file has that exact path).
 */
export function isClientRoute(pathname) {
  if (
    pathname.length > MAX_PATH_LEN ||
    pathname.includes('%') ||
    pathname.includes('\\') ||
    pathname.includes('\0')
  ) {
    return false;
  }
  const name = pathname.startsWith('/') ? pathname.slice(1) : pathname;
  if (name === '') {
    return true;
  }
  const segments = name.endsWith('/') ? name.slice(0, -1) : name;
  const parts = segments.split('/');
  if (parts.some((segment) => segment === '' || segment === '.' || segment === '..')) {
    return false;
  }
  const first = asciiLower(parts[0]);
  if (RESERVED_PREFIXES.includes(first) || first === HASHED_ASSETS_DIR) {
    return false;
  }
  const last = parts[parts.length - 1];
  if (last.includes('.')) {
    return false;
  }
  return true;
}
