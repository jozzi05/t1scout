import { test } from 'node:test';
import assert from 'node:assert/strict';
import { bootstrapAuth, withCredentials } from '../lib/auth.mjs';
import { createClient, runRealtimeCase } from '../lib/runner.mjs';
import { fakeSocket, storage } from './fake-socket.mjs';
import { ACCESS_TOKEN, JWT, SECRET, fakeAuth, json } from './fake-auth.mjs';

const auth = { subject: 'compat-phone', roles: ['admin'] };
const c = {
  id: 'rt-storage-010', socket: storage, auth,
  request: { method: 'POST', path: '/api/v3/entries', headers: { Authorization: 'Bearer ${jwt}' }, body: { sgv: 123 } },
  expect: { status: 201, events: [{ name: 'create' }] },
};
const leftover = { _id: '65a4f00000000000000000bb', name: 'compat-phone', roles: ['admin'], accessToken: 'old' };

/** A fake server whose v3 POST emits `create` on /storage; `echo` is added to the response body. */
async function storageServer(t, { echo, ...options } = {}) {
  let namespace;
  const fake = fakeAuth({
    ...options,
    act: (req, res) => {
      if (req.method !== 'POST' || req.url !== '/api/v3/entries') return json(res, 404, {});
      namespace.to('entries').emit('create', { colName: 'entries', doc: { sgv: 123, subject: 'compat-phone' } });
      json(res, 201, { status: 201, ...echo });
    },
  });
  const server = await fakeSocket(t, fake.handler);
  namespace = server.namespace;
  const subscribes = [];
  namespace.on('connection', (peer) => peer.on('subscribe', (payload, ack) => {
    subscribes.push(payload);
    peer.join(payload.collections);
    ack({ success: payload.accessToken === ACCESS_TOKEN, collections: payload.collections });
  }));
  return { fake, url: server.url, subscribes };
}

test('bootstrapAuth replaces a leftover subject, reads its access token and exchanges it for a JWT', async (t) => {
  const { url, fake } = await storageServer(t, { subjects: [leftover] });
  const credentials = await bootstrapAuth(createClient(url, SECRET), auth);
  assert.deepEqual(credentials, { accessToken: ACCESS_TOKEN, jwt: JWT });
  assert.deepEqual(fake.calls.map((x) => `${x.method} ${x.path}`), [
    'GET /api/v2/authorization/subjects',
    `DELETE /api/v2/authorization/subjects/${leftover._id}`,
    'POST /api/v2/authorization/subjects',
    'GET /api/v2/authorization/subjects',
    `GET /api/v2/authorization/request/${ACCESS_TOKEN}`,
  ]);
  assert.deepEqual(JSON.parse(fake.calls[2].body).roles, ['admin']);
  assert.equal(fake.calls[4].headers['api-secret'], undefined);
  assert.deepEqual(fake.subjects.map((s) => s.name), ['compat-phone']);
});

test('withCredentials fills the subscribe token and Bearer JWT without changing the case', () => {
  const before = structuredClone(c);
  const { socket, request } = withCredentials(c, { accessToken: ACCESS_TOKEN, jwt: JWT });
  assert.deepEqual(socket.subscribe.payload, { collections: ['entries'], accessToken: ACCESS_TOKEN });
  assert.deepEqual(request.headers, { Authorization: `Bearer ${JWT}` });
  assert.equal(request.auth, false);
  assert.deepEqual(c, before);
});

test('runRealtimeCase subscribes with the token, posts with the JWT only and removes the subject', async (t) => {
  const { url, fake, subscribes } = await storageServer(t);
  const { problems, response } = await runRealtimeCase(createClient(url, SECRET), c, url);
  assert.deepEqual(problems, []);
  assert.deepEqual(subscribes, [{ collections: ['entries'], accessToken: ACCESS_TOKEN }]);
  const post = fake.calls.find((x) => x.path === '/api/v3/entries');
  assert.equal(post.headers.authorization, `Bearer ${JWT}`);
  assert.equal(post.headers['api-secret'], undefined);
  assert.deepEqual(response.ack, { success: true, collections: ['entries'] });
  assert.deepEqual(response.events, [{ name: 'create', payload: { colName: 'entries', doc: { sgv: 123, subject: 'compat-phone' } } }]);
  assert.deepEqual(fake.subjects, []);
  assert.doesNotMatch(JSON.stringify(response), new RegExp(`${ACCESS_TOKEN}|${JWT}`));
});

test('runRealtimeCase refuses a response echoing the JWT without printing it', async (t) => {
  const { url, fake } = await storageServer(t, { echo: { note: JWT } });
  await assert.rejects(runRealtimeCase(createClient(url, SECRET), c, url), (error) => {
    assert.equal(error.message, 'refusing to record or compare a response containing credentials');
    return true;
  });
  assert.deepEqual(fake.subjects, []);
});

test('a failed JWT request names the step and status, never the token', async (t) => {
  const { url } = await storageServer(t, { jwtStatus: 401 });
  await assert.rejects(runRealtimeCase(createClient(url, SECRET), c, url), { message: 'auth: JWT request answered 401' });
});

test('a thrown request error is replaced so a URL holding the token is not reported', async () => {
  let created = false;
  const request = async ({ method, path }) => {
    if (path.includes('/request/')) throw new Error(`fetch failed for ${path}`);
    if (method === 'POST') created = true;
    return { status: 200, body: created ? [{ name: 'compat-phone', accessToken: ACCESS_TOKEN }] : [] };
  };
  await assert.rejects(bootstrapAuth(request, auth), { message: 'auth: request a JWT failed' });
});

test('without the v2 subject API the case stops before connecting', async (t) => {
  const { url, namespace } = await fakeSocket(t, (req, res) => json(res, req.method === 'DELETE' ? 200 : 404, {}));
  let connected = false;
  namespace.on('connection', () => { connected = true; });
  await assert.rejects(runRealtimeCase(createClient(url, SECRET), c, url), { message: 'auth: list subjects answered 404' });
  assert.equal(connected, false);
});
