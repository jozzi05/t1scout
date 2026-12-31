// HTTP cases with the v2 auth bootstrap: validation, `${accessToken}` substitution, no harness secret, cleanup.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { CASE_ID, validateCase } from '../lib/cases.mjs';
import { withCredentials } from '../lib/auth.mjs';
import { createClient, runCase } from '../lib/runner.mjs';
import { ACCESS_TOKEN, JWT, SECRET, fakeAuth, json } from './fake-auth.mjs';

const auth = { subject: 'compat-phone', roles: ['readable'] };
const queryCase = {
  id: 'auth-v1-012-token-readable', title: 't', spec: 'docs/api/auth.md', auth,
  request: { method: 'GET', path: '/api/v1/verifyauth?token=${accessToken}' },
  expect: { status: 200 },
};
const headerCase = {
  ...queryCase, id: 'auth-v1-020-token-in-api-secret',
  request: { method: 'GET', path: '/api/v1/experiments/test', headers: { 'api-secret': '${accessToken}' } },
  expect: { status: 401 },
};
const file = (c) => `${c.id}.json`;
const withRequest = (c, request) => ({ ...c, request: { method: 'GET', ...request } });

/** A fake Nightscout answering the case paths with `answer(req)`; returns its URL and the fake's state. */
async function server(t, { answer = () => [200, { ok: true }], ...options } = {}) {
  const fake = fakeAuth({ ...options, act: (req, res) => json(res, ...answer(req)) });
  const s = createServer(fake.handler);
  await new Promise((resolve) => s.listen(0, '127.0.0.1', resolve));
  t.after(() => new Promise((resolve) => s.close(resolve)));
  return { fake, url: `http://127.0.0.1:${s.address().port}` };
}

const caseCalls = (fake) => fake.calls.filter((x) => x.path.startsWith('/api/v1/verifyauth')
  || x.path.startsWith('/api/v1/experiments'));

test('auth-v<N> case ids are accepted', () => {
  assert.equal(CASE_ID.exec('auth-v1-012-bad-secret')[1], 'auth-v1-012');
  assert.equal(CASE_ID.exec('auth-perm-003'), null);
});

test('an HTTP case may use auth with ${accessToken} as the whole ?token= or api-secret value', () => {
  assert.deepEqual(validateCase(queryCase, file(queryCase)), []);
  assert.deepEqual(validateCase(headerCase, file(headerCase)), []);
});

test('${accessToken} requires auth', () => {
  const c = { ...queryCase, auth: undefined };
  assert.deepEqual(validateCase(c, file(c)), ['${accessToken} requires auth']);
});

test('${accessToken} anywhere but a whole api-secret or ?token= value is refused', () => {
  const misplaced = [
    { path: '/api/v1/verifyauth?token=x${accessToken}' },
    { path: '/api/v1/verifyauth?secret=${accessToken}' },
    { path: '/api/v1/${accessToken}' },
    { path: '/api/v1/verifyauth', headers: { 'x-token': '${accessToken}' } },
    { path: '/api/v1/verifyauth', body: { token: '${accessToken}' } },
  ];
  for (const request of misplaced) {
    const c = withRequest(queryCase, request);
    assert.deepEqual(validateCase(c, file(c)), ['${accessToken} must be the whole api-secret header or ?token= value'],
      JSON.stringify(request));
  }
});

test('a partial ${accessToken} api-secret header is misplaced and a literal secret', () => {
  const c = withRequest(queryCase, { path: '/api/v1/verifyauth', headers: { 'api-secret': 'x${accessToken}' } });
  assert.deepEqual(validateCase(c, file(c)), [
    '${accessToken} must be the whole api-secret header or ?token= value',
    'a case with auth takes its credential from the bootstrap',
  ]);
});

test('a case with auth sends no literal api-secret or Authorization', () => {
  for (const headers of [{ 'api-secret': 'wrong-secret' }, { Authorization: 'Bearer literal' }]) {
    const c = withRequest(queryCase, { path: queryCase.request.path, headers });
    assert.deepEqual(validateCase(c, file(c)), ['a case with auth takes its credential from the bootstrap']);
  }
});

test('without auth a literal api-secret is allowed (bad-secret cases)', () => {
  const c = withRequest({ ...queryCase, id: 'auth-v1-012-bad-secret', auth: undefined },
    { path: '/api/v1/verifyauth', headers: { 'api-secret': 'wrong-secret' } });
  assert.deepEqual(validateCase(c, file(c)), []);
});

test('withCredentials fills the query token and the api-secret header without changing the case', () => {
  const before = structuredClone([queryCase, headerCase]);
  const credentials = { accessToken: 'phone-0123+/', jwt: JWT };
  const query = withCredentials(queryCase, credentials).request;
  assert.equal(query.path, '/api/v1/verifyauth?token=phone-0123%2B%2F');
  assert.equal(query.auth, false);
  const header = withCredentials(headerCase, credentials).request;
  assert.deepEqual(header.headers, { 'api-secret': 'phone-0123+/' });
  assert.equal(header.path, '/api/v1/experiments/test');
  assert.equal(header.auth, false);
  assert.deepEqual([queryCase, headerCase], before);
});

test('runCase sends the bootstrapped token in the query, never the harness secret, and removes the subject', async (t) => {
  const { url, fake } = await server(t);
  const { problems, response } = await runCase(createClient(url, SECRET), queryCase);
  assert.deepEqual(problems, []);
  assert.deepEqual(response.body, { ok: true });
  const [call] = caseCalls(fake);
  assert.equal(call.path, '/api/v1/verifyauth');
  assert.equal(call.headers['api-secret'], undefined);
  assert.ok(fake.calls.some((x) => x.path === '/api/v2/authorization/subjects' && x.method === 'POST'));
  assert.deepEqual(fake.subjects, []);
});

test('runCase sends the bootstrapped token as the api-secret header and nothing else', async (t) => {
  const { url, fake } = await server(t, { answer: () => [401, { status: 401 }] });
  const { problems } = await runCase(createClient(url, SECRET), headerCase);
  assert.deepEqual(problems, []);
  const [call] = caseCalls(fake);
  assert.equal(call.headers['api-secret'], ACCESS_TOKEN);
  assert.deepEqual(fake.subjects, []);
});

test('runCase refuses a response echoing the token and still removes the subject', async (t) => {
  const { url, fake } = await server(t, { answer: () => [200, { echo: ACCESS_TOKEN }] });
  await assert.rejects(runCase(createClient(url, SECRET), queryCase), (error) => {
    assert.equal(error.message, 'refusing to record or compare a response containing credentials');
    return true;
  });
  assert.deepEqual(fake.subjects, []);
});

test('a failed case request names the step, never the URL holding the token, and removes the subject', async (t) => {
  const { url, fake } = await server(t);
  const client = createClient(url, SECRET);
  const request = async (options) => {
    if (options.path.startsWith('/api/v1/verifyauth')) throw new Error(`fetch failed for ${options.path}`);
    return client(options);
  };
  await assert.rejects(runCase(request, queryCase), (error) => {
    assert.equal(error.message, 'auth: the case request failed');
    assert.doesNotMatch(error.message, new RegExp(ACCESS_TOKEN));
    return true;
  });
  assert.deepEqual(fake.subjects, []);
});

test('a failed bootstrap removes the subject it created', async (t) => {
  const { url, fake } = await server(t, { jwtStatus: 401 });
  await assert.rejects(runCase(createClient(url, SECRET), queryCase), { message: 'auth: JWT request answered 401' });
  assert.ok(fake.calls.some((x) => x.path === '/api/v2/authorization/subjects' && x.method === 'POST'));
  assert.deepEqual(fake.subjects, []);
  assert.deepEqual(caseCalls(fake), []);
});
