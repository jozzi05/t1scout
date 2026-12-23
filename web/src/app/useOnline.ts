import { useSyncExternalStore } from 'react';

function subscribe(onStoreChange: () => void): () => void {
  window.addEventListener('online', onStoreChange);
  window.addEventListener('offline', onStoreChange);
  return () => {
    window.removeEventListener('online', onStoreChange);
    window.removeEventListener('offline', onStoreChange);
  };
}

function getSnapshot(): boolean {
  return navigator.onLine;
}

/**
 * Tracks browser connectivity via `navigator.onLine` and window `online`/`offline` events.
 * Does not pause TanStack Query: data pages stay on TanStack's default event-driven behaviour.
 * Client-only SPA (no SSR), so no server snapshot is passed.
 */
export function useOnline(): boolean {
  return useSyncExternalStore(subscribe, getSnapshot);
}
