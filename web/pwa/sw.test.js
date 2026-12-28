// Service worker logic, route mirror and precache mapping tests.
// Runs with `node --test 'pwa/*.test.js'` via `mise run test:web`.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

import { HASHED_ASSETS_DIR, isClientRoute, MAX_PATH_LEN, RESERVED_PREFIXES } from './routes.js';
import {
  CACHE_PREFIX,
  cacheName,
  cleanupOldCaches,
  handleFetchEvent,
  INDEX_URL,
  installPrecache,
  precachePaths,
  precacheVersion,
} from './sw-logic.js';

const ORIGIN = 'https://t1scout.example';
const UI_RS_PATH = new URL('../../crates/t1scout/src/ui.rs', import.meta.url);
const SW_LOGIC_PATH = new URL('./sw-logic.js', import.meta.url);
const SW_ENTRY_PATH = new URL('./sw.js', import.meta.url);

test('route constants match crates/t1scout/src/ui.rs', () => {
  const rs = readFileSync(UI_RS_PATH, 'utf8');

  const prefixesMatch = rs.match(/const\s+RESERVED_PREFIXES:\s*\[&str;\s*\d+\]\s*=\s*\[([^\]]+)\]/);
  assert.ok(prefixesMatch, 'RESERVED_PREFIXES not found in ui.rs');
  const rustPrefixes = [...prefixesMatch[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);
  assert.deepEqual([...RESERVED_PREFIXES], rustPrefixes);

  const maxLenMatch = rs.match(/const\s+MAX_PATH_LEN:\s*usize\s*=\s*(\d+);/);
  assert.ok(maxLenMatch, 'MAX_PATH_LEN not found in ui.rs');
  assert.equal(MAX_PATH_LEN, Number(maxLenMatch[1]));

  const assetsDirMatch = rs.match(/const\s+HASHED_ASSETS_DIR:\s*&str\s*=\s*"([^"]+)";/);
  assert.ok(assetsDirMatch, 'HASHED_ASSETS_DIR not found in ui.rs');
  assert.equal(`${HASHED_ASSETS_DIR}/`, assetsDirMatch[1]);
});

test('isClientRoute mirrors resolves_paths in crates/t1scout/src/ui.rs', () => {
  const cases = [
    ['', true],
    ['/', true],
    ['/settings/profile', true],
    ['/settings/', true],
    ['/v1.2/settings/', true],
    ['/apiary', true],
    ['/icons', true],
    ['/api', false],
    ['/api/', false],
    ['/api/v1/entries', false],
    ['/pebble', false],
    ['/healthz/x', false],
    ['/socket.io/x', false],
    ['//api/v1/entries', false],
    ['//', false],
    ['/settings//x', false],
    ['/settings//', false],
    ['/API/v1/entries', false],
    ['/Api', false],
    ['/PEBBLE', false],
    ['/Socket.IO/x', false],
    ['/HealthZ', false],
    ['/assets', false],
    ['/assets/', false],
    ['/assets/foo', false],
    ['/Assets/foo', false],
    ['/missing.js', false],
    ['/favicon.svg/', false],
    ['/missing.js/', false],
    ['/assets/app-abc123.js/', false],
    ['/index.html/', false],
    ['/manifest.webmanifest/', false],
    ['/icons/missing.png', false],
    ['/../etc/passwd', false],
    ['/assets/../index.html', false],
    ['/./index.html', false],
    ['/.vite/manifest.json', false],
    ['/.vite/', false],
    ['/.vite', false],
    ['/assets/.hidden.js', false],
    ['/assets/.hidden.js/', false],
    ['/.well-known/x', false],
    ['/%2e%2e/x', false],
    ['/a%2fb', false],
    ['/a\\b', false],
    ['/a\0b', false],
    [`/${'a'.repeat(MAX_PATH_LEN)}`, false],
    [`/${'a'.repeat(MAX_PATH_LEN - 1)}`, true],
  ];
  for (const [pathname, expected] of cases) {
    assert.equal(isClientRoute(pathname), expected, `path ${JSON.stringify(pathname)}`);
  }
});

test('precachePaths maps Workbox entries to root-absolute paths', () => {
  assert.deepEqual(
    precachePaths(
      [
        { url: 'index.html', revision: 'a' },
        { url: 'assets/x-abc.js', revision: null },
        { url: 'manifest.webmanifest', revision: 'b' },
      ],
      'https://example.test/',
    ),
    ['/index.html', '/assets/x-abc.js', '/manifest.webmanifest'],
  );
});

test('precacheVersion returns 16 lowercase hex', async () => {
  const version = await precacheVersion([
    { url: 'index.html', revision: 'a' },
    { url: 'assets/x-abc.js', revision: null },
    { url: 'manifest.webmanifest', revision: 'b' },
  ]);
  assert.match(version, /^[0-9a-f]{16}$/);
});

test('precacheVersion is independent of entry order', async () => {
  const first = await precacheVersion([
    { url: 'index.html', revision: 'a' },
    { url: 'assets/x-abc.js', revision: null },
  ]);
  const reordered = await precacheVersion([
    { url: 'assets/x-abc.js', revision: null },
    { url: 'index.html', revision: 'a' },
  ]);
  assert.equal(reordered, first);
});

test('precacheVersion changes when a revision changes', async () => {
  const before = await precacheVersion([{ url: 'index.html', revision: 'a' }]);
  const after = await precacheVersion([{ url: 'index.html', revision: 'b' }]);
  assert.notEqual(after, before);
});

test('precacheVersion changes when a url changes', async () => {
  const before = await precacheVersion([{ url: 'index.html', revision: 'a' }]);
  const after = await precacheVersion([{ url: 'other.html', revision: 'a' }]);
  assert.notEqual(after, before);
});

test('sw-logic.js: no cache.put, cache.addAll only in installPrecache', () => {
  const source = readFileSync(SW_LOGIC_PATH, 'utf8');
  assert.doesNotMatch(source, /\bcache\.put\s*\(/, 'sw-logic.js must not call cache.put');
  const addMatches = [...source.matchAll(/\bcache\.add(?:All)?\s*\(/g)];
  const installFn = source.match(/function installPrecache[\s\S]*?\n\}/);
  assert.equal(addMatches.length, 1, 'sw-logic.js should call cache.addAll once');
  assert.equal(addMatches[0][0], 'cache.addAll(', 'sw-logic.js must only use cache.addAll');
  assert.ok(installFn, 'sw-logic.js missing installPrecache');
  assert.match(
    installFn[0],
    /\bcache\.addAll\s*\(/,
    'sw-logic.js cache.addAll must live inside installPrecache',
  );
});

test('pwa/sw.js: no cache.put/add/addAll', () => {
  const source = readFileSync(SW_ENTRY_PATH, 'utf8');
  assert.doesNotMatch(source, /\bcache\.put\s*\(/, 'pwa/sw.js must not call cache.put');
  const addMatches = [...source.matchAll(/\bcache\.add(?:All)?\s*\(/g)];
  assert.equal(addMatches.length, 0, 'pwa/sw.js must not call cache.add or cache.addAll');
});

test('installPrecache uses cache: reload only for unhashed root files', async () => {
  const added = [];
  const cachesApi = {
    async open(name) {
      assert.equal(name, cacheName('abc'));
      return {
        async addAll(requests) {
          added.push(...requests);
        },
      };
    },
  };
  class FakeRequest {
    constructor(url, init) {
      this.url = url;
      this.cache = init?.cache;
    }
  }
  await installPrecache(
    cachesApi,
    cacheName('abc'),
    ['/index.html', '/manifest.webmanifest', '/assets/app.js'],
    FakeRequest,
  );
  assert.deepEqual(
    added.map((req) => ({ url: req.url, cache: req.cache })),
    [
      { url: '/index.html', cache: 'reload' },
      { url: '/manifest.webmanifest', cache: 'reload' },
      { url: '/assets/app.js', cache: undefined },
    ],
  );
});

test('cleanupOldCaches deletes only stale t1scout-shell-* caches', async () => {
  const current = cacheName('newver');
  const deleted = [];
  const keys = [`${CACHE_PREFIX}old1`, `${CACHE_PREFIX}old2`, current, 'other-app-cache'];
  const cachesApi = {
    async keys() {
      return keys;
    },
    async delete(key) {
      deleted.push(key);
      return true;
    },
  };
  await cleanupOldCaches(cachesApi, current);
  assert.deepEqual(deleted, [`${CACHE_PREFIX}old1`, `${CACHE_PREFIX}old2`]);
});

test('passthrough table: reserved, API, non-GET, cross-origin and query-string requests never call respondWith', () => {
  const precacheSet = new Set(['/index.html', '/assets/x.js']);
  const cases = [
    { url: `${ORIGIN}/api/v1/entries`, method: 'GET', mode: 'cors' },
    { url: `${ORIGIN}/API/v1/x`, method: 'GET', mode: 'navigate' },
    { url: `${ORIGIN}/socket.io/?EIO=4`, method: 'GET', mode: 'cors' },
    { url: `${ORIGIN}/healthz`, method: 'GET', mode: 'navigate' },
    { url: `${ORIGIN}/pebble`, method: 'GET', mode: 'navigate' },
    { url: `${ORIGIN}/settings`, method: 'POST', mode: 'cors' },
    { url: 'https://other.example/index.html', method: 'GET', mode: 'cors' },
    { url: `${ORIGIN}/assets/x.js?v=1`, method: 'GET', mode: 'no-cors' },
  ];

  for (const spec of cases) {
    let responded = false;
    const event = {
      request: { url: spec.url, method: spec.method, mode: spec.mode },
      respondWith() {
        responded = true;
      },
    };
    const handled = handleFetchEvent(event, {
      origin: ORIGIN,
      precacheSet,
      name: cacheName('v1'),
      cachesApi: {},
    });
    assert.equal(handled, false, `${spec.method} ${spec.url}`);
    assert.equal(responded, false, `respondWith called for ${spec.method} ${spec.url}`);
  }
});

test('precache GET serves from current cache without network', async () => {
  const precachedResponse = new Response('cached-asset');
  let networkCalls = 0;
  let promised;
  const event = {
    request: { url: `${ORIGIN}/assets/x.js`, method: 'GET', mode: 'no-cors' },
    respondWith(p) {
      promised = p;
    },
  };
  const cachesApi = {
    async open() {
      return {
        async match() {
          return precachedResponse;
        },
      };
    },
  };
  const handled = handleFetchEvent(event, {
    origin: ORIGIN,
    precacheSet: new Set(['/index.html', '/assets/x.js']),
    name: cacheName('v1'),
    cachesApi,
    fetchFn: async () => {
      networkCalls += 1;
      return new Response('network');
    },
  });
  assert.equal(handled, true);
  assert.equal(await promised, precachedResponse);
  assert.equal(networkCalls, 0);
});

test('precache GET serves from current cache when name is a Promise', async () => {
  const precachedResponse = new Response('cached-asset');
  let networkCalls = 0;
  let promised;
  const event = {
    request: { url: `${ORIGIN}/assets/x.js`, method: 'GET', mode: 'no-cors' },
    respondWith(p) {
      promised = p;
    },
  };
  const cachesApi = {
    async open() {
      return {
        async match() {
          return precachedResponse;
        },
      };
    },
  };
  const handled = handleFetchEvent(event, {
    origin: ORIGIN,
    precacheSet: new Set(['/index.html', '/assets/x.js']),
    name: Promise.resolve(cacheName('v1')),
    cachesApi,
    fetchFn: async () => {
      networkCalls += 1;
      return new Response('network');
    },
  });
  assert.equal(handled, true);
  assert.equal(await promised, precachedResponse);
  assert.equal(networkCalls, 0);
});

for (const status of [404, 500]) {
  test(`HTTP ${status} on navigation passes through instead of serving cached index.html`, async () => {
    const serverError = new Response('nope', { status });
    let cacheMatchCalls = 0;
    let promised;
    const event = {
      request: { url: `${ORIGIN}/reports`, method: 'GET', mode: 'navigate' },
      respondWith(p) {
        promised = p;
      },
    };
    const cachesApi = {
      async open() {
        return {
          async match() {
            cacheMatchCalls += 1;
            return new Response('cached-index');
          },
        };
      },
    };
    const handled = handleFetchEvent(event, {
      origin: ORIGIN,
      precacheSet: new Set([INDEX_URL]),
      name: cacheName('v1'),
      cachesApi,
      fetchFn: async () => serverError,
    });
    assert.equal(handled, true);
    const response = await promised;
    assert.equal(response, serverError);
    assert.equal(response.status, status);
    assert.equal(cacheMatchCalls, 0);
  });
}

test('HTTP 503 on navigation falls back to cached index.html', async () => {
  const cachedIndex = new Response('<html>shell</html>');
  let promised;
  const event = {
    request: { url: `${ORIGIN}/reports`, method: 'GET', mode: 'navigate' },
    respondWith(p) {
      promised = p;
    },
  };
  const cachesApi = {
    async open() {
      return {
        async match(key) {
          return key === INDEX_URL ? cachedIndex : undefined;
        },
      };
    },
  };
  const handled = handleFetchEvent(event, {
    origin: ORIGIN,
    precacheSet: new Set([INDEX_URL]),
    name: cacheName('v1'),
    cachesApi,
    fetchFn: async () => new Response('upstream unavailable', { status: 503 }),
  });
  assert.equal(handled, true);
  assert.equal(await promised, cachedIndex);
});

test('HTTP 503 on navigation with no cached index.html passes the upstream response through', async () => {
  const upstream = new Response('upstream unavailable', { status: 503 });
  let promised;
  const event = {
    request: { url: `${ORIGIN}/reports`, method: 'GET', mode: 'navigate' },
    respondWith(p) {
      promised = p;
    },
  };
  const cachesApi = {
    async open() {
      return {
        async match() {
          return undefined;
        },
      };
    },
  };
  const handled = handleFetchEvent(event, {
    origin: ORIGIN,
    precacheSet: new Set([INDEX_URL]),
    name: cacheName('v1'),
    cachesApi,
    fetchFn: async () => upstream,
  });
  assert.equal(handled, true);
  assert.equal(await promised, upstream);
});

test('network failure on navigation falls back to cached index.html', async () => {
  const cachedIndex = new Response('<html>shell</html>');
  let promised;
  const event = {
    request: { url: `${ORIGIN}/reports`, method: 'GET', mode: 'navigate' },
    respondWith(p) {
      promised = p;
    },
  };
  const cachesApi = {
    async open() {
      return {
        async match(key) {
          return key === INDEX_URL ? cachedIndex : undefined;
        },
      };
    },
  };
  const handled = handleFetchEvent(event, {
    origin: ORIGIN,
    precacheSet: new Set([INDEX_URL]),
    name: cacheName('v1'),
    cachesApi,
    fetchFn: async () => {
      throw new TypeError('Failed to fetch');
    },
  });
  assert.equal(handled, true);
  assert.equal(await promised, cachedIndex);
});
