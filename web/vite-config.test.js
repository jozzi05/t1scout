// The dev proxy in vite.config.ts: only the dev server forwards server routes to the Rust server, never
// Vitest (mode `test` or VITEST set; specs must not reach a local server with real health data), and only
// exact server prefixes are forwarded. Resolves the real config the way Vite and Vitest do. Runs with
// `node --test`.
import assert from 'node:assert/strict';
import { afterEach, beforeEach, test } from 'node:test';
import { fileURLToPath } from 'node:url';

import { resolveConfig } from 'vite';

const CONFIG_FILE = fileURLToPath(new URL('vite.config.ts', import.meta.url));
const DEFAULT_TARGET = 'http://127.0.0.1:1337';
const ENV = 'T1SCOUT_DEV_API';
const VITEST_ENV = 'VITEST';
const savedEnv = process.env[ENV];
const savedVitest = process.env[VITEST_ENV];

beforeEach(() => {
  delete process.env[VITEST_ENV];
});

afterEach(() => {
  if (savedEnv === undefined) delete process.env[ENV];
  else process.env[ENV] = savedEnv;
  if (savedVitest === undefined) delete process.env[VITEST_ENV];
  else process.env[VITEST_ENV] = savedVitest;
});

async function proxyFor(command, mode) {
  const config = await resolveConfig(
    { configFile: CONFIG_FILE, mode, logLevel: 'silent' },
    command,
  );
  return config.server.proxy;
}

/** Keys of `proxy` that forward `url`, matched the way Vite matches them (`^` keys are regexes). */
function forwarding(proxy, url) {
  return Object.keys(proxy).filter((key) =>
    key.startsWith('^') ? new RegExp(key).test(url) : url.startsWith(key),
  );
}

test('Vitest (mode test) gets no proxy', async () => {
  process.env[ENV] = 'http://127.0.0.1:9';
  assert.equal(await proxyFor('serve', 'test'), undefined);
});

test('VITEST in the environment gets no proxy even for serve+development', async () => {
  process.env[VITEST_ENV] = 'true';
  process.env[ENV] = 'not a url';
  assert.equal(await proxyFor('serve', 'development'), undefined);
});

test('a production build gets no proxy', async () => {
  assert.equal(await proxyFor('build', 'production'), undefined);
});

test('the dev server forwards the four server prefixes to the default target', async () => {
  delete process.env[ENV];
  const proxy = await proxyFor('serve', 'development');
  assert.ok(proxy);
  assert.equal(Object.keys(proxy).length, 4);
  for (const options of Object.values(proxy)) assert.equal(options.target, DEFAULT_TARGET);

  for (const url of [
    '/api',
    '/api/',
    '/api/v1/entries.json?count=10',
    '/api?x=1',
    '/healthz',
    '/pebble',
    '/pebble?count=2',
    '/socket.io/?EIO=4&transport=websocket',
  ]) {
    assert.equal(forwarding(proxy, url).length, 1, url);
  }
  const [socketIo] = forwarding(proxy, '/socket.io/');
  assert.equal(proxy[socketIo].ws, true);

  for (const url of [
    '/',
    '/apiary',
    '/pebbles',
    '/healthzz',
    '/socket.iox',
    '/socketxio/',
    '/settings/api',
  ]) {
    assert.deepEqual(forwarding(proxy, url), [], url);
  }
});

test('T1SCOUT_DEV_API overrides the target', async () => {
  process.env[ENV] = 'http://192.0.2.1:8080';
  const proxy = await proxyFor('serve', 'development');
  for (const options of Object.values(proxy)) assert.equal(options.target, 'http://192.0.2.1:8080');
});

test('an empty T1SCOUT_DEV_API falls back to the default', async () => {
  process.env[ENV] = '';
  const proxy = await proxyFor('serve', 'development');
  for (const options of Object.values(proxy)) assert.equal(options.target, DEFAULT_TARGET);
});

test('an invalid T1SCOUT_DEV_API fails loudly', async () => {
  for (const value of ['not a url', 'file:///tmp/x']) {
    process.env[ENV] = value;
    await assert.rejects(proxyFor('serve', 'development'), undefined, value);
  }
});
