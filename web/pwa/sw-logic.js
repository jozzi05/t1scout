// Pure service worker logic (ESM, unit-tested in web/pwa/sw.test.js).
// Imported by web/pwa/sw.js, which vite-plugin-pwa bundles into a classic script at dist/sw.js.
//
// No runtime caching: the only cache write is `cache.addAll` during install.
// API responses, auth, /socket.io, /pebble and /healthz are never stored in Cache Storage.

import { HASHED_ASSETS_DIR, isClientRoute } from './routes.js';

export const CACHE_PREFIX = 't1scout-shell-';
export const INDEX_URL = '/index.html';
const PROXY_UNAVAILABLE_STATUSES = new Set([502, 503, 504]);

export function cacheName(version) {
  return `${CACHE_PREFIX}${version}`;
}

/** Root-absolute pathnames for Workbox `{ url, revision }` entries, resolved against the worker scope. */
export function precachePaths(entries, scope) {
  return entries.map((entry) => new URL(entry.url, scope).pathname);
}

/**
 * First 16 lowercase hex characters of the SHA-256 over the sorted `url + '\0' + (revision ?? '')` list.
 * Independent of Workbox array order; any url or revision change changes the result.
 */
export async function precacheVersion(entries) {
  const canonical = entries
    .map((entry) => `${entry.url}\0${entry.revision ?? ''}`)
    .sort()
    .join('\n');
  const digest = await globalThis.crypto.subtle.digest(
    'SHA-256',
    new TextEncoder().encode(canonical),
  );
  return Array.from(new Uint8Array(digest), (byte) => byte.toString(16).padStart(2, '0'))
    .join('')
    .slice(0, 16);
}

export function precacheRequests(precache, RequestCtor = Request) {
  const hashedPrefix = `/${HASHED_ASSETS_DIR}/`;
  return precache.map((url) =>
    url.startsWith(hashedPrefix) ? new RequestCtor(url) : new RequestCtor(url, { cache: 'reload' }),
  );
}

export async function installPrecache(cachesApi, name, precache, RequestCtor = Request) {
  const cache = await cachesApi.open(name);
  await cache.addAll(precacheRequests(precache, RequestCtor));
}

export async function cleanupOldCaches(cachesApi, currentName) {
  const keys = await cachesApi.keys();
  await Promise.all(
    keys
      .filter((key) => key.startsWith(CACHE_PREFIX) && key !== currentName)
      .map((key) => cachesApi.delete(key)),
  );
}

/**
 * Allowlist decision for a fetch request:
 * - `'precache'`: same-origin GET with no query string whose pathname is in `precacheSet`
 * - `'navigate'`: same-origin GET navigation request passing `isClientRoute()`
 * - `null`: passthrough (do not call `event.respondWith`)
 */
export function matchFetch(request, origin, precacheSet) {
  if (request.method !== 'GET') {
    return null;
  }
  let url;
  try {
    url = new URL(request.url);
  } catch {
    return null;
  }
  if (url.origin !== origin) {
    return null;
  }
  if (url.search === '' && precacheSet.has(url.pathname)) {
    return 'precache';
  }
  if (request.mode === 'navigate' && isClientRoute(url.pathname)) {
    return 'navigate';
  }
  return null;
}

export async function cacheFirst(request, { cachesApi, name, fetchFn = fetch }) {
  const cache = await cachesApi.open(await name);
  const cached = await cache.match(request);
  if (cached) {
    return cached;
  }
  return fetchFn(request);
}

export async function networkFirstIndex(request, { cachesApi, name, fetchFn = fetch }) {
  let upstream;
  try {
    upstream = await fetchFn(request);
    if (!PROXY_UNAVAILABLE_STATUSES.has(upstream.status)) {
      return upstream;
    }
  } catch {
    // Fall through to cached index.html on network failure.
  }
  const cache = await cachesApi.open(await name);
  const cached = await cache.match(INDEX_URL);
  // Without a cached shell, keep the proxy's own error page rather than a generic network error.
  return cached ?? upstream ?? Response.error();
}

export function handleFetchEvent(event, { origin, precacheSet, name, cachesApi, fetchFn = fetch }) {
  const match = matchFetch(event.request, origin, precacheSet);
  if (match === 'precache') {
    event.respondWith(cacheFirst(event.request, { cachesApi, name, fetchFn }));
    return true;
  }
  if (match === 'navigate') {
    event.respondWith(networkFirstIndex(event.request, { cachesApi, name, fetchFn }));
    return true;
  }
  return false;
}
