// Installability: Chromium reports no installability errors for the release build (`mise run build`).
// Uses the full Chromium build (`channel: 'chromium'`, new headless): the headless shell has no install
// support. A persistent context, because Chromium never offers installation in an incognito profile, which
// every non-persistent Playwright context is. Runs with `node --test 'e2e/*.test.js'` via
// `mise run test:ui:embedded`; not part of `mise run test:web`.
import assert from 'node:assert/strict';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, before, test } from 'node:test';

import { chromium } from 'playwright';

import { startServer } from './server.js';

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

/** Opens `url` in a new page and returns it with a CDP session for it. */
async function open(url) {
  const page = await context.newPage();
  await page.goto(url, { waitUntil: 'networkidle' });
  return { page, cdp: await context.newCDPSession(page) };
}

test('the manifest linked from the UI parses without errors', async () => {
  const { page, cdp } = await open(`${server.baseUrl}/`);
  try {
    const manifest = await cdp.send('Page.getAppManifest');
    assert.equal(manifest.url, `${server.baseUrl}/manifest.webmanifest`);
    assert.deepEqual(manifest.errors, []);
  } finally {
    await page.close();
  }
});

test('Chromium reports no installability errors', async () => {
  const { page, cdp } = await open(`${server.baseUrl}/`);
  try {
    const { installabilityErrors } = await cdp.send('Page.getInstallabilityErrors');
    assert.deepEqual(installabilityErrors, []);
  } finally {
    await page.close();
  }
});

test('the installability check does report errors for a page without a manifest', async () => {
  const { page, cdp } = await open('about:blank');
  try {
    const { installabilityErrors } = await cdp.send('Page.getInstallabilityErrors');
    assert.notDeepEqual(installabilityErrors, []);
  } finally {
    await page.close();
  }
});
