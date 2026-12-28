// Installability and offline shell: Chromium reports no installability errors for the release build
// (`mise run build`), the service worker caches only the shell, and `/` + `/reports` load offline.
// Uses the full Chromium build (`channel: 'chromium'`, new headless): the headless shell has no install
// support. A persistent context, because Chromium never offers installation in an incognito profile, which
// every non-persistent Playwright context is. Runs with `node --test 'e2e/*.test.js'` via
// `mise run test:ui:embedded`; not part of `mise run test:web`.
import assert from 'node:assert/strict';
import { readdirSync } from 'node:fs';
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, relative, sep } from 'node:path';
import { after, before, test } from 'node:test';
import { fileURLToPath } from 'node:url';

import { chromium } from 'playwright';

import { webManifest } from '../pwa/plugin.ts';
import { readStyles } from '../pwa/read-styles.js';
import { startServer } from './server.js';

const DIST_DIR = fileURLToPath(new URL('../dist/', import.meta.url));

/** Every file under `web/dist` except `sw.js` and hidden (`.`-prefixed) paths such as `.vite/`, as sorted root-absolute paths. */
function distPrecachePaths() {
  const paths = [];
  for (const entry of readdirSync(DIST_DIR, { recursive: true, withFileTypes: true })) {
    if (!entry.isFile()) {
      continue;
    }
    const rel = relative(DIST_DIR, join(entry.parentPath, entry.name)).split(sep).join('/');
    if (rel === 'sw.js' || rel.split('/').some((segment) => segment.startsWith('.'))) {
      continue;
    }
    paths.push(`/${rel}`);
  }
  return paths.sort();
}

const ARTIFACTS_DIR = fileURLToPath(new URL('../test-results/pwa/', import.meta.url));

let server;
let profileDir;
let context;

before(async () => {
  server = await startServer();
  profileDir = await mkdtemp(join(tmpdir(), 't1scout-pwa-profile-'));
  context = await chromium.launchPersistentContext(profileDir, { channel: 'chromium' });
});

after(async () => {
  await context?.close();
  if (profileDir) await rm(profileDir, { recursive: true, force: true });
  await server?.stop();
});

async function saveFailureArtifacts(page, name) {
  await mkdir(ARTIFACTS_DIR, { recursive: true });
  await page
    .screenshot({ path: join(ARTIFACTS_DIR, `${name}.png`), fullPage: true })
    .catch(() => {});
  await writeFile(join(ARTIFACTS_DIR, 'server.log'), server.log());
}

/** Opens `url` in a new page and returns it with a CDP session for it. */
async function open(url) {
  const page = await context.newPage();
  await page.goto(url, { waitUntil: 'networkidle' });
  return { page, cdp: await context.newCDPSession(page) };
}

/** Waits until the service worker is active and controlling `page`. */
async function waitForController(page) {
  await page.evaluate(async () => {
    await navigator.serviceWorker.ready;
    if (navigator.serviceWorker.controller) return;
    await new Promise((resolve) => {
      navigator.serviceWorker.addEventListener('controllerchange', resolve, { once: true });
    });
  });
}

test('the manifest linked from the UI parses without errors', async () => {
  const { page, cdp } = await open(`${server.baseUrl}/`);
  try {
    const manifest = await cdp.send('Page.getAppManifest');
    assert.equal(manifest.url, `${server.baseUrl}/manifest.webmanifest`);
    assert.deepEqual(manifest.errors, []);
    const shippedResponse = await fetch(`${server.baseUrl}/manifest.webmanifest`);
    assert.equal(shippedResponse.status, 200);
    const shipped = await shippedResponse.json();
    const expected = webManifest(readStyles());
    assert.equal(shipped.theme_color, expected.theme_color);
    assert.equal(shipped.background_color, expected.background_color);
  } catch (error) {
    await saveFailureArtifacts(page, 'manifest');
    throw error;
  } finally {
    await page.close();
  }
});

test('Chromium reports no installability errors', async () => {
  const { page, cdp } = await open(`${server.baseUrl}/`);
  try {
    const { installabilityErrors } = await cdp.send('Page.getInstallabilityErrors');
    assert.deepEqual(installabilityErrors, []);
  } catch (error) {
    await saveFailureArtifacts(page, 'installability');
    throw error;
  } finally {
    await page.close();
  }
});

test('the installability check does report errors for a page without a manifest', async () => {
  const { page, cdp } = await open('about:blank');
  try {
    const { installabilityErrors } = await cdp.send('Page.getInstallabilityErrors');
    const ids = installabilityErrors.map((entry) => entry.errorId);
    assert.ok(
      ids.includes('not-from-secure-origin'),
      `expected not-from-secure-origin in ${JSON.stringify(ids)}`,
    );
  } catch (error) {
    await saveFailureArtifacts(page, 'about-blank');
    throw error;
  } finally {
    await page.close();
  }
});

test('service worker activates, controls the page and caches only the built shell', async () => {
  const page = await context.newPage();
  const networkResponses = new Map();
  page.on('response', (response) => {
    const url = new URL(response.url());
    if (url.origin === server.baseUrl) {
      networkResponses.set(`${url.pathname}${url.search}`, response.fromServiceWorker());
    }
  });

  try {
    const expectedPrecache = distPrecachePaths();
    assert.ok(expectedPrecache.includes('/index.html'), 'dist is missing /index.html');

    await page.goto(`${server.baseUrl}/`, { waitUntil: 'networkidle' });
    await waitForController(page);

    // Reload once under controller so every request goes through the worker's fetch handler.
    await page.goto(`${server.baseUrl}/settings`, { waitUntil: 'networkidle' });
    await page.getByTestId('settings-heading').waitFor({ state: 'visible' });

    const apiPath = '/api/v1/status.json';
    const socketPath = '/socket.io/?EIO=4&transport=polling';
    await page.evaluate(
      async ({ api, socket }) => {
        await fetch(api).catch(() => {});
        await fetch(socket).catch(() => {});
      },
      { api: apiPath, socket: socketPath },
    );

    assert.equal(networkResponses.get(apiPath), false, 'API response must not come from SW');
    assert.equal(
      networkResponses.get(socketPath),
      false,
      'socket.io response must not come from SW',
    );

    const cacheEntries = await page.evaluate(async () => {
      const keys = await globalThis.caches.keys();
      const result = {};
      for (const key of keys) {
        const cache = await globalThis.caches.open(key);
        const requests = await cache.keys();
        result[key] = requests.map((req) => new URL(req.url).pathname).sort();
      }
      return result;
    });

    const cacheNames = Object.keys(cacheEntries);
    assert.equal(cacheNames.length, 1, `expected one cache, got ${JSON.stringify(cacheNames)}`);
    assert.match(cacheNames[0], /^t1scout-shell-[0-9a-f]{16}$/);
    assert.deepEqual(cacheEntries[cacheNames[0]], expectedPrecache);
  } catch (error) {
    await saveFailureArtifacts(page, 'privacy');
    throw error;
  } finally {
    await page.close();
  }
});

test('shell routes load offline from the service worker with CSP and offline banner', async () => {
  const page = await context.newPage();
  const cspErrors = [];
  const pageErrors = [];
  page.on('console', (message) => {
    if (message.type() === 'error' && /Content Security Policy/i.test(message.text())) {
      cspErrors.push(message.text());
    }
  });
  page.on('pageerror', (error) => pageErrors.push(String(error)));

  await page.addInitScript(() => {
    globalThis.__cspViolations = [];
    globalThis.addEventListener('securitypolicyviolation', (event) => {
      globalThis.__cspViolations.push(`${event.violatedDirective}: ${event.blockedURI}`);
    });
  });

  let cleanupError;
  try {
    await page.goto(`${server.baseUrl}/`, { waitUntil: 'networkidle' });
    await waitForController(page);

    await server.kill();
    await context.setOffline(true);

    for (const { path, heading } of [
      { path: '/', heading: 'dashboard-heading' },
      { path: '/reports', heading: 'reports-heading' },
    ]) {
      const response = await page.goto(`${server.baseUrl}${path}`, { waitUntil: 'networkidle' });
      assert.ok(response, `expected a response for ${path}`);
      assert.equal(response.fromServiceWorker(), true, `${path} should be served by SW`);
      assert.ok(
        response.headers()['content-security-policy'],
        `${path} should keep its CSP header offline`,
      );
      await page.getByTestId(heading).waitFor({ state: 'visible' });
      await page.getByTestId('offline-alert').waitFor({ state: 'visible' });
    }

    const violations = await page.evaluate(() => globalThis.__cspViolations);
    assert.deepEqual(violations, []);
    assert.deepEqual(cspErrors, []);
    assert.deepEqual(pageErrors, []);

    await assert.rejects(
      page.goto(`${server.baseUrl}/api/v1/entries`, { waitUntil: 'commit' }),
      'offline navigation to /api/v1/entries must not be served by SW',
    );
  } catch (error) {
    await saveFailureArtifacts(page, 'offline');
    throw error;
  } finally {
    for (const step of [
      () => context.setOffline(false),
      () => server.restart(),
      () => page.close(),
    ]) {
      try {
        await step();
      } catch (error) {
        cleanupError ??= error;
      }
    }
  }
  if (cleanupError) {
    throw cleanupError;
  }
});
