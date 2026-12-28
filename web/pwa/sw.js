// injectManifest entry: Vite bundles this file with routes.js and sw-logic.js into classic dist/sw.js,
// then workbox-build replaces self.__WB_MANIFEST with the hashed precache list.
import {
  cacheName,
  cleanupOldCaches,
  handleFetchEvent,
  installPrecache,
  precachePaths,
  precacheVersion,
} from './sw-logic.js';

const entries = self.__WB_MANIFEST;
const paths = precachePaths(entries, self.registration.scope);
const precacheSet = new Set(paths);
const cacheNameReady = precacheVersion(entries).then(cacheName);

self.addEventListener('install', (event) => {
  event.waitUntil(
    cacheNameReady.then((name) =>
      installPrecache(caches, name, paths).then(() => self.skipWaiting()),
    ),
  );
});

self.addEventListener('activate', (event) => {
  event.waitUntil(
    cacheNameReady.then((name) => cleanupOldCaches(caches, name).then(() => self.clients.claim())),
  );
});

self.addEventListener('fetch', (event) => {
  handleFetchEvent(event, {
    origin: self.location.origin,
    precacheSet,
    name: cacheNameReady,
    cachesApi: caches,
    fetchFn: fetch,
  });
});
