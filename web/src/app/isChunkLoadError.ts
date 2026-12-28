const CHUNK_ERROR_SNIPPETS = [
  'Failed to fetch dynamically imported module',
  'error loading dynamically imported module',
  'Importing a module script failed',
] as const;

const VITE_PRELOAD_ERROR_PREFIX = 'Unable to preload CSS for ';

/**
 * Returns `true` when `error` looks like a stale-chunk dynamic import failure from Chromium,
 * Firefox, WebKit, or Vite's CSS preloader.
 *
 * `isModuleNotFoundError` in `@tanstack/router-core` (utils.ts) is the upstream check. Router-core
 * exports it, but `@tanstack/react-router` does not re-export it, and importing it would make
 * router-core a direct dependency for a few lines. This copy also deliberately differs: it matches
 * the snippets anywhere in the message (upstream only at the start) and also catches Vite's
 * `Unable to preload CSS for` error, so don't swap it for the upstream one.
 */
export function isChunkLoadError(error: unknown): boolean {
  if (!(error instanceof Error)) {
    return false;
  }
  const { message } = error;
  if (message.startsWith(VITE_PRELOAD_ERROR_PREFIX)) {
    return true;
  }
  return CHUNK_ERROR_SNIPPETS.some((snippet) => message.includes(snippet));
}
