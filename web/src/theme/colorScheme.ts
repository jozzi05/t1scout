import { useSyncExternalStore } from 'react';

export type ColorSchemePreference = 'system' | 'light' | 'dark';
export const colorSchemeKey = 't1scout.colorScheme';

export function isColorSchemePreference(value: unknown): value is ColorSchemePreference {
  return value === 'system' || value === 'light' || value === 'dark';
}

const listeners = new Set<() => void>();
let memoryOverride: ColorSchemePreference | undefined;

function readScheme(): ColorSchemePreference {
  if (memoryOverride !== undefined) return memoryOverride;
  try {
    const stored = localStorage.getItem(colorSchemeKey);
    return isColorSchemePreference(stored) ? stored : 'system';
  } catch {
    return 'system';
  }
}

// Only the blocking public script sets the document scheme at startup.
function applyChange(scheme: ColorSchemePreference) {
  const { dataset } = document.documentElement;
  if (scheme === 'system') delete dataset.colorScheme;
  else dataset.colorScheme = scheme;
  listeners.forEach((notify) => {
    notify();
  });
}

function setScheme(scheme: ColorSchemePreference) {
  try {
    if (scheme === 'system') localStorage.removeItem(colorSchemeKey);
    else localStorage.setItem(colorSchemeKey, scheme);
    memoryOverride = undefined;
  } catch {
    memoryOverride = scheme;
  }
  applyChange(scheme);
}

function onStorage(event: StorageEvent) {
  // A null key means another tab cleared storage.
  if (event.key !== colorSchemeKey && event.key !== null) return;
  memoryOverride = undefined;
  applyChange(readScheme());
}

function subscribe(notify: () => void) {
  listeners.add(notify);
  if (listeners.size === 1) window.addEventListener('storage', onStorage);
  return () => {
    listeners.delete(notify);
    if (listeners.size === 0) window.removeEventListener('storage', onStorage);
  };
}

export function useColorScheme() {
  return [useSyncExternalStore(subscribe, readScheme), setScheme] as const;
}
