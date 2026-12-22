const CHUNK_ERROR_SNIPPETS = [
  'Failed to fetch dynamically imported module',
  'error loading dynamically imported module',
  'Importing a module script failed',
] as const;

const VITE_PRELOAD_ERROR_PREFIX = 'Unable to preload CSS for ';

/**
 * Returns `true` when `error` looks like a stale-chunk dynamic import failure from Chromium,
 * Firefox, WebKit, or Vite's CSS preloader.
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
