// Service worker logic, route mirror and precache builder tests.
// Runs with `node --test 'pwa/*.test.js'` via `mise run test:web`.
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';

import {
  buildServiceWorkerScript,
  collectPrecacheFiles,
  computePrecacheVersion,
  emitServiceWorker,
  SERVICE_WORKER_FILE,
} from './sw-build.js';
import { HASHED_ASSETS_DIR, isClientRoute, MAX_PATH_LEN, RESERVED_PREFIXES } from './routes.js';
import {
  CACHE_PREFIX,
  cacheName,
  cleanupOldCaches,
  handleFetchEvent,
  INDEX_URL,
  installPrecache,
} from './sw-logic.js';

const ORIGIN = 'https://t1scout.example';
const UI_RS_PATH = new URL('../../crates/t1scout/src/ui.rs', import.meta.url);
const ROUTES_JS_PATH = new URL('./routes.js', import.meta.url);
const SW_LOGIC_PATH = new URL('./sw-logic.js', import.meta.url);

function withTempDir(fn) {
  const dir = mkdtempSync(join(tmpdir(), 't1scout-sw-test-'));
  try {
    return fn(dir);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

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

test('collectPrecacheFiles includes index.html, excludes sw.js and keeps sorted root paths', () => {
  withTempDir((dir) => {
    mkdirSync(join(dir, 'assets'), { recursive: true });
    mkdirSync(join(dir, 'icons'), { recursive: true });
    writeFileSync(join(dir, 'index.html'), '<html></html>');
    writeFileSync(join(dir, SERVICE_WORKER_FILE), '// sw');
    writeFileSync(join(dir, 'assets', 'app-abc12345.js'), 'console.log(1);');
    writeFileSync(join(dir, 'icons', 'icon-192.png'), 'png');

    const files = collectPrecacheFiles(dir);
    assert.deepEqual(files, ['/assets/app-abc12345.js', '/icons/icon-192.png', '/index.html']);
    assert.equal(files.includes(`/${SERVICE_WORKER_FILE}`), false);
  });
});

test('collectPrecacheFiles skips .vite/manifest.json and a root .hidden file', () => {
  withTempDir((dir) => {
    mkdirSync(join(dir, 'assets'), { recursive: true });
    mkdirSync(join(dir, '.vite'), { recursive: true });
    writeFileSync(join(dir, 'index.html'), '<html></html>');
    writeFileSync(join(dir, SERVICE_WORKER_FILE), '// sw');
    writeFileSync(join(dir, 'assets', 'app-abc12345.js'), 'console.log(1);');
    writeFileSync(join(dir, '.vite', 'manifest.json'), '{}');
    writeFileSync(join(dir, '.hidden'), 'secret');

    const files = collectPrecacheFiles(dir);
    assert.deepEqual(files, ['/assets/app-abc12345.js', '/index.html']);
  });
});

test('computePrecacheVersion is unchanged when only .vite/manifest.json changes', () => {
  withTempDir((dir) => {
    mkdirSync(join(dir, '.vite'), { recursive: true });
    writeFileSync(join(dir, 'index.html'), '<html></html>');
    writeFileSync(join(dir, '.vite', 'manifest.json'), '{"v":1}');
    const files = collectPrecacheFiles(dir);
    const initial = computePrecacheVersion(dir, files);
    writeFileSync(join(dir, '.vite', 'manifest.json'), '{"v":2}');
    const afterManifestChange = computePrecacheVersion(dir, collectPrecacheFiles(dir));
    assert.equal(afterManifestChange, initial);
  });
});

test('computePrecacheVersion changes on content change and on rename', () => {
  withTempDir((dir) => {
    mkdirSync(join(dir, 'assets'), { recursive: true });
    const fileA = join(dir, 'assets', 'a.js');
    const fileB = join(dir, 'assets', 'b.js');
    writeFileSync(fileA, 'v1');
    const initial = computePrecacheVersion(dir, collectPrecacheFiles(dir));
    assert.match(initial, /^[0-9a-f]{16}$/);

    writeFileSync(fileA, 'v2');
    const afterContentChange = computePrecacheVersion(dir, collectPrecacheFiles(dir));
    assert.notEqual(afterContentChange, initial);

    renameSync(fileA, fileB);
    const afterRename = computePrecacheVersion(dir, collectPrecacheFiles(dir));
    assert.notEqual(afterRename, afterContentChange);
  });
});

test('emitServiceWorker throws when /index.html is missing', () => {
  withTempDir((dir) => {
    mkdirSync(join(dir, 'assets'), { recursive: true });
    writeFileSync(join(dir, 'assets', 'app-abc12345.js'), 'console.log(1);');
    assert.throws(() => emitServiceWorker(dir, '.'), /\/index\.html/);
  });
});

test('emitted classic sw.js has no import/export statements', () => {
  const script = buildServiceWorkerScript(['/index.html'], '0123456789abcdef');
  assert.doesNotMatch(script, /^\s*import\b/m);
  assert.doesNotMatch(script, /^\s*export\b/m);
  assert.match(script, /const PRECACHE = \[\s*"\/index\.html"\s*\];/);
  assert.match(script, /const VERSION = "0123456789abcdef";/);
});

test('source scan: no cache.put, and cache.add/addAll only inside installPrecache', () => {
  const swLogic = readFileSync(SW_LOGIC_PATH, 'utf8');
  const routes = readFileSync(ROUTES_JS_PATH, 'utf8');
  const emitted = buildServiceWorkerScript(['/index.html'], '0123456789abcdef', {
    routesSource: routes,
    swLogicSource: swLogic,
  });

  for (const [label, source] of [
    ['sw-logic.js', swLogic],
    ['emitted dist/sw.js', emitted],
  ]) {
    assert.doesNotMatch(source, /\bcache\.put\s*\(/, `${label} must not call cache.put`);
    const addMatches = [...source.matchAll(/\bcache\.add(?:All)?\s*\(/g)];
    assert.equal(addMatches.length, 1, `${label} should call cache.addAll once`);
    assert.equal(addMatches[0][0], 'cache.addAll(', `${label} must only use cache.addAll`);
    const installFn = source.match(/function installPrecache[\s\S]*?\n\}/);
    assert.ok(installFn, `${label} missing installPrecache`);
    assert.match(
      installFn[0],
      /\bcache\.addAll\s*\(/,
      `${label} cache.addAll must live inside installPrecache`,
    );
  }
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
