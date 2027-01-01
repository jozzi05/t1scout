import { test } from 'node:test';
import assert from 'node:assert/strict';
import { prepare, runCase, setupDocs, touchedCollections } from '../lib/runner.mjs';
import { validateCase } from '../lib/cases.mjs';

const PROFILE_LIST = '/api/v1/profile.json?count=1000';
const LEFTOVER_A = '65a4f00000000000000000c1';
const LEFTOVER_B = '65a4f00000000000000000c2';
const SETUP_ID = '65A4F00000000000000000D1';
const SECRET_BODY = { leaked: 'do-not-put-this-in-the-error' };

const jsonHeaders = { get: (name) => (name === 'content-type' ? 'application/json' : null) };

const profileDoc = (overrides = {}) => ({
  defaultProfile: 'Synthetic',
  startDate: '2026-01-15T00:00:00.000Z',
  units: 'mmol',
  store: { Synthetic: { dia: 5, timezone: 'UTC', units: 'mmol' } },
  ...overrides,
});

function profileCase(overrides = {}) {
  return {
    id: 'v1-profile-003',
    title: 'Current profile',
    spec: 'docs/api/v1/profile.md',
    setup: { profile: [profileDoc({ _id: SETUP_ID }), profileDoc({ startDate: '2026-01-16T00:00:00.000Z' })] },
    request: { method: 'GET', path: '/api/v1/profile/current' },
    expect: { status: 200 },
    t1scout: { pending: true },
    ...overrides,
  };
}

function fakeRequest(handler) {
  const calls = [];
  const request = async (req) => {
    calls.push({ method: req.method, path: req.path, body: req.body });
    return handler(req, calls);
  };
  request.calls = calls;
  return request;
}

const ok = (body = []) => ({ status: 200, headers: jsonHeaders, body });
const calls = (request) => request.calls.map(({ method, path }) => `${method} ${path}`);

test('touchedCollections includes profile for /profile and /profiles paths', () => {
  for (const path of [
    '/api/v1/profile', '/api/v1/profile.json?count=1', '/api/v1/profile/', '/api/v1/profile/current',
    '/api/v1/profile/65a4f00000000000000000c1', '/api/v1/profile?keep=10', '/api/v1/profiles',
    '/api/v1/profiles.json?find[startDate][$gte]=2026-01-01',
  ]) {
    assert.deepEqual(touchedCollections({ request: { path } }), ['profile'], path);
  }
  for (const path of ['/api/v1/profilex', '/api/v1/profilesx', '/api/v3/profile', '/api/v1/entries.json']) {
    assert.equal(touchedCollections({ request: { path } }).includes('profile'), false, path);
  }
  assert.deepEqual(touchedCollections({ setup: { profile: [profileDoc()] }, request: { path: '/api/v1/entries' } }),
    ['entries', 'profile']);
});

test('validateCase accepts setup.profile and setupDocs returns it literally, never generated', () => {
  assert.deepEqual(validateCase(profileCase(), 'v1-profile-003.json'), []);
  const profile = [profileDoc()];
  assert.deepEqual(setupDocs({ profile }).profile, profile);
  assert.deepEqual(setupDocs({ generated: { seed: 1, readings: 2 } }).profile, []);
});

test('profile reset deletes every listed id and verifies', async () => {
  let lists = 0;
  const request = fakeRequest((req) => {
    if (req.method === 'GET' && req.path === PROFILE_LIST) {
      lists += 1;
      return ok(lists === 1 ? [{ _id: LEFTOVER_A }, { _id: LEFTOVER_B }] : []);
    }
    if (req.method === 'DELETE' && req.path.startsWith('/api/v1/profile/')) return ok({});
    if (req.method === 'GET' && req.path === '/api/v1/profile/current') return ok(null);
    throw new Error(`unexpected ${req.method} ${req.path}`);
  });
  await runCase(request, profileCase({ setup: undefined }));
  assert.deepEqual(calls(request), [
    `GET ${PROFILE_LIST}`,
    `DELETE /api/v1/profile/${LEFTOVER_A}`,
    `DELETE /api/v1/profile/${LEFTOVER_B}`,
    `GET ${PROFILE_LIST}`,
    'GET /api/v1/profile/current',
  ]);
});

test('profile setup is posted as one array after the reset, and its _ids are kept', async () => {
  const request = fakeRequest((req) => {
    if (req.method === 'GET' && req.path === PROFILE_LIST) return ok([]);
    if (req.method === 'POST' && req.path === '/api/v1/profile') return ok(req.body);
    throw new Error(`unexpected ${req.method} ${req.path}`);
  });
  const c = profileCase();
  const knownIds = await prepare(request, c);
  assert.deepEqual(calls(request), [`GET ${PROFILE_LIST}`, `GET ${PROFILE_LIST}`, 'POST /api/v1/profile']);
  assert.deepEqual(request.calls[2].body, c.setup.profile);
  assert.equal(knownIds.has(SETUP_ID.toLowerCase()), true);
  assert.equal(knownIds.has('undefined'), false);
});

test('a profile case makes no entries, treatments, devicestatus or activity call', async () => {
  const request = fakeRequest((req) => {
    if (!req.path.startsWith('/api/v1/profile')) throw new Error(`other collection ${req.path}`);
    return ok(req.method === 'GET' ? [] : {});
  });
  await runCase(request, profileCase({ request: { method: 'GET', path: '/api/v1/profiles' } }));
  assert.equal(request.calls.every((c) => c.path.startsWith('/api/v1/profile')), true);
});

test('profile reset and seed errors name the path and status and omit the body', async () => {
  const listFails = fakeRequest(() => ({ status: 404, headers: jsonHeaders, body: SECRET_BODY }));
  await assert.rejects(() => prepare(listFails, profileCase()), { message: `reset ${PROFILE_LIST} answered 404` });

  const deleteFails = fakeRequest((req) => (req.method === 'GET'
    ? ok([{ _id: LEFTOVER_A }])
    : { status: 500, headers: jsonHeaders, body: SECRET_BODY }));
  await assert.rejects(() => prepare(deleteFails, profileCase()),
    { message: `reset /api/v1/profile/${LEFTOVER_A} answered 500` });

  const badId = fakeRequest(() => ok([{ _id: 'not-a-hex-id', note: 'do-not-put-this-in-the-error' }]));
  await assert.rejects(() => prepare(badId, profileCase()),
    { message: `reset ${PROFILE_LIST} returned a non-24-hex _id` });

  let lists = 0;
  const leftover = fakeRequest((req) => {
    if (req.method === 'GET') return ok(lists++ === 0 ? [] : [{ _id: LEFTOVER_A }]);
    return ok({});
  });
  await assert.rejects(() => prepare(leftover, profileCase()), { message: 'reset profile left 1 documents' });

  const seedFails = fakeRequest((req) => (req.method === 'GET'
    ? ok([])
    : { status: 400, headers: jsonHeaders, body: SECRET_BODY }));
  await assert.rejects(() => prepare(seedFails, profileCase()), { message: 'setup profile answered 400' });
});
