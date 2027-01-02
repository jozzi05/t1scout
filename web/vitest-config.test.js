// The Vitest config in vitest.config.ts has no dev proxy, even when T1SCOUT_DEV_API is set, so specs
// cannot reach a local server holding real health data. Resolves vitest.config.ts and vite.config.ts
// with Vite's resolveConfig, and checks the screenshot settings. Runs with `node --test`.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

import { resolveConfig } from 'vite';

const VITEST_CONFIG_FILE = fileURLToPath(new URL('vitest.config.ts', import.meta.url));
const VITE_CONFIG_FILE = fileURLToPath(new URL('vite.config.ts', import.meta.url));
const ENV = 'T1SCOUT_DEV_API';

test('vitest.config.ts gets no proxy even when T1SCOUT_DEV_API is set', async () => {
  const savedEnv = process.env[ENV];
  process.env[ENV] = 'http://127.0.0.1:9';
  try {
    const config = await resolveConfig(
      { configFile: VITEST_CONFIG_FILE, logLevel: 'silent' },
      'serve',
    );
    assert.equal(config.server.proxy, undefined);
  } finally {
    if (savedEnv === undefined) delete process.env[ENV];
    else process.env[ENV] = savedEnv;
  }
});

test('vite.config.ts configures the dev proxy for serve only and anchors route prefixes', async () => {
  const savedEnv = process.env[ENV];
  delete process.env[ENV];
  try {
    const serve = await resolveConfig(
      { configFile: VITE_CONFIG_FILE, logLevel: 'silent' },
      'serve',
    );
    const proxy = serve.server.proxy ?? {};
    const keys = Object.keys(proxy);
    assert.equal(keys.length, 4);

    const patterns = keys.map((key) => new RegExp(key));
    for (const path of ['/apiary', '/pebbles', '/settings/api']) {
      assert.equal(
        patterns.some((pattern) => pattern.test(path)),
        false,
        `${path} should not match any proxy key`,
      );
    }
    for (const path of ['/api/v1/entries', '/healthz', '/pebble', '/socket.io/']) {
      assert.equal(
        patterns.filter((pattern) => pattern.test(path)).length,
        1,
        `${path} should match exactly one proxy key`,
      );
    }

    const socketIoKey = keys.find((key) => new RegExp(key).test('/socket.io/'));
    assert.ok(socketIoKey);
    assert.equal(proxy[socketIoKey].ws, true);

    process.env[ENV] = 'not a url';
    await assert.doesNotReject(() =>
      resolveConfig({ configFile: VITE_CONFIG_FILE, logLevel: 'silent' }, 'build'),
    );
  } finally {
    if (savedEnv === undefined) delete process.env[ENV];
    else process.env[ENV] = savedEnv;
  }
});

// Review screenshots are taken only on demand (`mise run screenshots:web`, T1SCOUT_SCREENSHOTS=1); failure
// pictures are always kept for debugging a failed run.
async function resolveWithScreenshots(value) {
  const saved = process.env.T1SCOUT_SCREENSHOTS;
  if (value === undefined) delete process.env.T1SCOUT_SCREENSHOTS;
  else process.env.T1SCOUT_SCREENSHOTS = value;
  try {
    return await resolveConfig({ configFile: VITEST_CONFIG_FILE, logLevel: 'silent' }, 'serve');
  } finally {
    if (saved === undefined) delete process.env.T1SCOUT_SCREENSHOTS;
    else process.env.T1SCOUT_SCREENSHOTS = saved;
  }
}

test('vitest.config.ts turns screenshots off unless T1SCOUT_SCREENSHOTS is 1', async () => {
  assert.equal((await resolveWithScreenshots(undefined)).test.provide.screenshots, false);
  assert.equal((await resolveWithScreenshots('0')).test.provide.screenshots, false);
  assert.equal((await resolveWithScreenshots('1')).test.provide.screenshots, true);
});

test('vitest.config.ts keeps failure screenshots in test-results/attachments', async () => {
  const { test: config } = await resolveWithScreenshots(undefined);
  assert.equal(config.attachmentsDir, 'test-results/attachments');
  for (const instance of config.browser.instances) {
    assert.notEqual(instance.screenshotFailures, false, instance.name);
  }
  assert.notEqual(config.browser.screenshotFailures, false);
});
