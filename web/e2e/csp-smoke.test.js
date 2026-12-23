// CSP smoke test: the release binary (`mise run build`) serves the built UI, and the app runs in headless
// Chromium under the server's Content Security Policy without a single violation. Proves the policy in
// crates/t1scout/src/ui.rs and the build (no inline scripts or styles, no data: URLs) fit together.
// Runs with `node --test 'e2e/*.test.js'` via `mise run test:ui:embedded`; not part of `mise run test:web`.
import assert from 'node:assert/strict';
import { mkdir, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { after, before, test } from 'node:test';
import { fileURLToPath } from 'node:url';

import { chromium } from 'playwright';

import { startServer } from './server.js';

// Screenshot and server log of a failed page check (not committed; CI uploads them when the job fails).
const ARTIFACTS_DIR = fileURLToPath(new URL('../test-results/csp-smoke/', import.meta.url));

// Kept equal to CONTENT_SECURITY_POLICY in crates/t1scout/src/ui.rs on purpose: a change there must be seen here.
const CSP =
  "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self'; font-src 'self'; " +
  "connect-src 'self'; worker-src 'self'; manifest-src 'self'; object-src 'none'; base-uri 'none'; " +
  "form-action 'self'; frame-ancestors 'none'";

let server;
let browser;
let baseUrl;

before(async () => {
  server = await startServer();
  baseUrl = server.baseUrl;
  browser = await chromium.launch();
});

after(async () => {
  await browser?.close();
  await server?.stop();
});

test('the UI is served with the exact Content Security Policy', async () => {
  const response = await fetch(`${baseUrl}/`);
  assert.equal(response.status, 200);
  assert.equal(response.headers.get('content-security-policy'), CSP);
});

test('the blocking theme script is served as JavaScript', async () => {
  const response = await fetch(`${baseUrl}/color-scheme.js`);
  assert.equal(response.status, 200);
  assert.match(response.headers.get('content-type'), /^(text|application)\/javascript(?:;|$)/i);
});

test('the saved theme is applied at startup under the release CSP', async () => {
  const context = await browser.newContext({ colorScheme: 'light' });
  try {
    await context.addInitScript(() => {
      localStorage.setItem('t1scout.colorScheme', 'dark');
      globalThis.__cspViolations = [];
      globalThis.addEventListener('securitypolicyviolation', (event) => {
        globalThis.__cspViolations.push(event.violatedDirective);
      });
      // Modules also run before DOMContentLoaded. Only the public script applies the initial scheme.
      globalThis.addEventListener('DOMContentLoaded', () => {
        globalThis.__initialScheme = globalThis.document.documentElement.dataset.colorScheme;
      });
    });
    const page = await context.newPage();
    await page.goto(`${baseUrl}/`);
    assert.equal(await page.evaluate(() => globalThis.__initialScheme), 'dark');
    assert.deepEqual(await page.evaluate(() => globalThis.__cspViolations), []);
  } finally {
    await context.close();
  }
});

for (const { path, heading } of [
  { path: '/', heading: 'dashboard-heading' },
  { path: '/settings', heading: 'settings-heading' },
  { path: '/settings/', heading: 'settings-heading' },
  { path: '/settings/x', heading: 'not-found-heading' },
  { path: '/dev/components', heading: 'not-found-heading' },
]) {
  test(`${path} renders ${heading} without CSP violations or failed requests`, async () => {
    const page = await browser.newPage();
    try {
      const cspErrors = [];
      const pageErrors = [];
      const failedResponses = [];
      const failedRequests = [];
      page.on('console', (message) => {
        if (message.type() === 'error' && /Content Security Policy/i.test(message.text())) {
          cspErrors.push(message.text());
        }
      });
      page.on('pageerror', (error) => pageErrors.push(String(error)));
      page.on('response', (response) => {
        if (new URL(response.url()).origin === baseUrl && response.status() >= 400) {
          failedResponses.push(`${response.status()} ${response.url()}`);
        }
      });
      page.on('requestfailed', (request) =>
        failedRequests.push(`${request.url()}: ${request.failure()?.errorText ?? 'failed'}`),
      );
      // Collected inside the page; the listener is installed before any of the app's scripts run.
      await page.addInitScript(() => {
        globalThis.__cspViolations = [];
        globalThis.addEventListener('securitypolicyviolation', (event) => {
          globalThis.__cspViolations.push(`${event.violatedDirective}: ${event.blockedURI}`);
        });
      });

      try {
        const response = await page.goto(`${baseUrl}${path}`, { waitUntil: 'networkidle' });
        assert.equal(response?.status(), 200);
        await page.getByTestId(heading).waitFor({ state: 'visible' });
        assert.equal(await page.getByTestId('catalog-page').count(), 0);

        const violations = await page.evaluate(() => globalThis.__cspViolations);
        assert.deepEqual(violations, []);
        assert.deepEqual(cspErrors, []);
        assert.deepEqual(pageErrors, []);
        assert.deepEqual(failedResponses, []);
        assert.deepEqual(failedRequests, []);
      } catch (error) {
        // For debugging a failed run; CI uploads test-results/ when the job fails.
        const name = path === '/' ? 'root' : path.replaceAll('/', '_').replace(/^_/, '');
        await mkdir(ARTIFACTS_DIR, { recursive: true });
        await page
          .screenshot({ path: join(ARTIFACTS_DIR, `${name}.png`), fullPage: true })
          .catch(() => {});
        await writeFile(join(ARTIFACTS_DIR, 'server.log'), server.log());
        throw error;
      }
    } finally {
      await page.close();
    }
  });
}

test('client-side navigation loads a lazy route chunk without CSP violations or failed requests', async () => {
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  try {
    const cspErrors = [];
    const pageErrors = [];
    const failedResponses = [];
    const failedRequests = [];
    const loadedChunks = [];
    let trackingNavigation = false;

    page.on('console', (message) => {
      if (message.type() === 'error' && /Content Security Policy/i.test(message.text())) {
        cspErrors.push(message.text());
      }
    });
    page.on('pageerror', (error) => pageErrors.push(String(error)));
    page.on('response', (response) => {
      const url = new URL(response.url());
      if (url.origin === baseUrl && response.status() >= 400) {
        failedResponses.push(`${response.status()} ${response.url()}`);
      }
      if (
        trackingNavigation &&
        url.origin === baseUrl &&
        url.pathname.startsWith('/assets/') &&
        url.pathname.endsWith('.js')
      ) {
        loadedChunks.push(url.pathname);
      }
    });
    page.on('requestfailed', (request) =>
      failedRequests.push(`${request.url()}: ${request.failure()?.errorText ?? 'failed'}`),
    );
    await page.addInitScript(() => {
      globalThis.__cspViolations = [];
      globalThis.addEventListener('securitypolicyviolation', (event) => {
        globalThis.__cspViolations.push(`${event.violatedDirective}: ${event.blockedURI}`);
      });
    });

    try {
      const response = await page.goto(`${baseUrl}/`, { waitUntil: 'networkidle' });
      assert.equal(response?.status(), 200);
      await page.getByTestId('dashboard-heading').waitFor({ state: 'visible' });

      trackingNavigation = true;
      await page.getByTestId('app-shell-nav-link-settings').click();
      await page.getByTestId('settings-heading').waitFor({ state: 'visible' });

      assert.ok(loadedChunks.length > 0, 'expected client-side navigation to load a lazy JS chunk');
      const violations = await page.evaluate(() => globalThis.__cspViolations);
      assert.deepEqual(violations, []);
      assert.deepEqual(cspErrors, []);
      assert.deepEqual(pageErrors, []);
      assert.deepEqual(failedResponses, []);
      assert.deepEqual(failedRequests, []);
    } catch (error) {
      await mkdir(ARTIFACTS_DIR, { recursive: true });
      await page
        .screenshot({ path: join(ARTIFACTS_DIR, 'client-nav.png'), fullPage: true })
        .catch(() => {});
      await writeFile(join(ARTIFACTS_DIR, 'server.log'), server.log());
      throw error;
    }
  } finally {
    await page.close();
  }
});
