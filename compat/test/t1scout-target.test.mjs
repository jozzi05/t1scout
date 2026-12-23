import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdtempSync, mkdirSync, readFileSync, writeFileSync, rmSync, existsSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { fakeSocket, storage } from './fake-socket.mjs';
import { ACCESS_TOKEN, JWT, SECRET, fakeAuth } from './fake-auth.mjs';

const compat = join(dirname(fileURLToPath(import.meta.url)), '..');
const cli = join(compat, 'compat.mjs');

const recording = { status: 200, headers: { 'content-type': 'application/json' }, body: [{ sgv: 100 }] };
const mismatch = { status: 200, headers: { 'content-type': 'application/json' }, body: [{ sgv: 101 }] };

function writeTree(root, cases, expected = recording) {
  const casesDir = join(root, 'cases');
  const recordedDir = join(root, 'recorded');
  mkdirSync(casesDir);
  mkdirSync(recordedDir);
  for (const c of cases) {
    writeFileSync(join(casesDir, `${c.id}.json`), `${JSON.stringify(c, null, 2)}\n`);
    writeFileSync(join(recordedDir, `${c.id}.json`), `${JSON.stringify(expected, null, 2)}\n`);
  }
  return { casesDir, recordedDir };
}

function baseCase(id, t1scout) {
  const c = {
    id,
    title: id,
    spec: 'docs/api/v1/entries.md',
    request: { method: 'GET', path: '/api/v1/entries.json' },
    expect: { status: 200 },
  };
  if (t1scout) c.t1scout = t1scout;
  return c;
}

function listen(handler) {
  const server = createServer(handler);
  return new Promise((resolve) => {
    server.listen(0, '127.0.0.1', () => {
      const { port } = server.address();
      resolve({ server, url: `http://127.0.0.1:${port}` });
    });
  });
}

function json(res, status, body) {
  res.writeHead(status, { 'content-type': 'application/json' });
  res.end(JSON.stringify(body));
}

function runCli(args, env = {}) {
  return new Promise((resolve, reject) => {
    const child = spawn(process.execPath, [cli, ...args], {
      env: { ...process.env, ...env },
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    let stdout = '';
    let stderr = '';
    child.stdout.on('data', (d) => { stdout += d; });
    child.stderr.on('data', (d) => { stderr += d; });
    child.on('error', reject);
    child.on('close', (code) => resolve({ code, stdout, stderr }));
  });
}

function runCompare(args, env) {
  return runCli(['compare', ...args], env);
}

async function realtimeTarget(t, ack) {
  const root = mkdtempSync(join(tmpdir(), 'compat-rt-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const c = { id: 'rt-storage-003', title: 'Subscribe', socket: storage, t1scout: { pending: true } };
  const { casesDir, recordedDir } = writeTree(root, [c], {
    status: null, headers: {}, body: null, ack: { success: true }, events: [],
  });
  const { url, namespace } = await fakeSocket(t);
  namespace.on('connection', (peer) => peer.on('subscribe', (_data, reply) => reply(ack)));
  return { recordedDir, url, env: { COMPAT_CASES: casesDir }, out: join(root, 'out') };
}

test('compare --target t1scout exits 0 when the realtime case is pending', async (t) => {
  const { recordedDir, url, env } = await realtimeTarget(t, { success: false });
  const result = await runCompare(['--target', 't1scout', recordedDir, url], env);
  assert.equal(result.code, 0, result.stderr);
  assert.match(result.stdout, /pend  rt-storage-003\n +ack.success: true ≠ false/);
});

test('compare without --target fails a realtime recording mismatch', async (t) => {
  const { recordedDir, url, env } = await realtimeTarget(t, { success: false });
  const result = await runCompare([recordedDir, url], env);
  assert.equal(result.code, 1);
  assert.match(result.stdout, /DIFF  rt-storage-003\n +ack.success: true ≠ false/);
});

test('record and compare refuse credential-bearing acks without printing the values', async (t) => {
  const { recordedDir, url, env, out } = await realtimeTarget(t, { nested: { accessToken: 'synthetic-private' } });
  for (const args of [['record', url, '--out', out], ['compare', recordedDir, url]]) {
    const result = await runCli(args, env);
    assert.equal(result.code, 1);
    assert.match(result.stdout + result.stderr, /containing credentials/);
    assert.doesNotMatch(result.stdout + result.stderr, /synthetic-private/);
  }
  assert.equal(existsSync(join(out, 'rt-storage-003.json')), false);
});

test('compare --target t1scout exits 0 when every case is pending or an intended difference', async () => {
  const root = mkdtempSync(join(tmpdir(), 'compat-t1scout-'));
  const { casesDir, recordedDir } = writeTree(root, [
    baseCase('v1-entries-001', { pending: true }),
    baseCase('v1-entries-002', {
      differs: { reason: 'Anonymous reads are refused; public read is opt-in.', decision: 'docs/adr/0003-auth-and-audit.md' },
    }),
  ]);
  const { server, url } = await listen((req, res) => {
    if (req.method === 'DELETE' || req.method === 'POST') return json(res, 200, {});
    json(res, 200, mismatch.body);
  });
  try {
    const pendingAndIntended = await runCompare(
      ['--target', 't1scout', recordedDir, url],
      { COMPAT_CASES: casesDir },
    );
    assert.equal(pendingAndIntended.code, 0, pendingAndIntended.stdout + pendingAndIntended.stderr);
    assert.match(pendingAndIntended.stdout, /pend {2}v1-entries-001/);
    assert.match(pendingAndIntended.stdout, /xdiff v1-entries-002/);
  } finally {
    server.close();
    rmSync(root, { recursive: true, force: true });
  }
});

test('compare --target t1scout exits 1 on an unmarked difference', async () => {
  const root = mkdtempSync(join(tmpdir(), 'compat-t1scout-'));
  const { casesDir, recordedDir } = writeTree(root, [baseCase('v1-entries-001')]);
  const { server, url } = await listen((req, res) => {
    if (req.method === 'DELETE' || req.method === 'POST') return json(res, 200, {});
    json(res, 200, mismatch.body);
  });
  try {
    const unmarked = await runCompare(['--target', 't1scout', recordedDir, url], { COMPAT_CASES: casesDir });
    assert.equal(unmarked.code, 1, unmarked.stdout + unmarked.stderr);
  } finally {
    server.close();
    rmSync(root, { recursive: true, force: true });
  }
});

test('compare --target t1scout exits 1 on a stale marker', async () => {
  const root = mkdtempSync(join(tmpdir(), 'compat-t1scout-'));
  const { casesDir, recordedDir } = writeTree(root, [baseCase('v1-entries-001', { pending: true })]);
  const { server, url } = await listen((req, res) => {
    if (req.method === 'DELETE' || req.method === 'POST') return json(res, 200, {});
    json(res, 200, recording.body);
  });
  try {
    const stale = await runCompare(['--target', 't1scout', recordedDir, url], { COMPAT_CASES: casesDir });
    assert.equal(stale.code, 1, stale.stdout + stale.stderr);
    assert.match(stale.stdout, /STALE v1-entries-001/);
  } finally {
    server.close();
    rmSync(root, { recursive: true, force: true });
  }
});

test('--target other exits 2', async () => {
  const result = await runCli(['compare', '--target', 'other', 'recorded', 'http://127.0.0.1:1']);
  assert.equal(result.code, 2, result.stdout + result.stderr);
});

test('--target t1scout with record exits 2', async () => {
  const result = await runCli(['record', '--target', 't1scout', 'http://127.0.0.1:1']);
  assert.equal(result.code, 2, result.stdout + result.stderr);
});

test('compare --target t1scout exits 2 unless left is a directory and right is a URL', async () => {
  const root = mkdtempSync(join(tmpdir(), 'compat-t1scout-'));
  const { recordedDir } = writeTree(root, [baseCase('v1-entries-001')]);
  try {
    const swapped = await runCli(['compare', '--target', 't1scout', 'http://127.0.0.1:1', recordedDir]);
    assert.equal(swapped.code, 2, swapped.stdout + swapped.stderr);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('compare without --target t1scout ignores markers and fails a marked difference', async () => {
  const root = mkdtempSync(join(tmpdir(), 'compat-t1scout-'));
  const { casesDir, recordedDir } = writeTree(root, [
    baseCase('v1-entries-001', { pending: true }),
  ]);
  const { server, url } = await listen((req, res) => {
    if (req.method === 'DELETE' || req.method === 'POST') return json(res, 200, {});
    json(res, 200, mismatch.body);
  });
  try {
    const ignored = await runCompare([recordedDir, url], { COMPAT_CASES: casesDir });
    assert.equal(ignored.code, 1, ignored.stdout + ignored.stderr);
    assert.match(ignored.stdout, /DIFF {2}v1-entries-001/);
  } finally {
    server.close();
    rmSync(root, { recursive: true, force: true });
  }
});

const authCase = {
  id: 'rt-storage-010', title: 'Create', spec: 'docs/api/realtime.md', socket: storage,
  auth: { subject: 'compat-phone', roles: ['admin'] },
  request: { method: 'POST', path: '/api/v3/entries', headers: { Authorization: 'Bearer ${jwt}' }, body: { sgv: 123 } },
  expect: { status: 201, events: [{ name: 'create' }] },
  t1scout: { pending: true },
};

function authTree(t) {
  const root = mkdtempSync(join(tmpdir(), 'compat-auth-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  return { ...writeTree(root, [authCase]), out: join(root, 'out') };
}

test('record keeps the access token, JWT and API secret out of the recording and the output', async (t) => {
  const { casesDir, out } = authTree(t);
  const server = {};
  const fake = fakeAuth({
    act: (_req, res) => {
      server.namespace.emit('create', { colName: 'entries', doc: { sgv: 123, subject: 'compat-phone' } });
      json(res, 201, { status: 201 });
    },
  });
  Object.assign(server, await fakeSocket(t, fake.handler));
  server.namespace.on('connection', (peer) => peer.on('subscribe', (_payload, ack) => ack({ success: true })));
  const result = await runCli(['record', server.url, '--out', out], { COMPAT_CASES: casesDir, COMPAT_API_SECRET: SECRET });
  assert.equal(result.code, 0, result.stdout + result.stderr);
  const recorded = readFileSync(join(out, 'rt-storage-010.json'), 'utf8');
  assert.deepEqual(JSON.parse(recorded).events, [{ name: 'create', payload: { colName: 'entries', doc: { sgv: 123, subject: 'compat-phone' } } }]);
  const sha1 = createHash('sha1').update(SECRET).digest('hex');
  for (const value of [ACCESS_TOKEN, JWT, SECRET, sha1]) {
    assert.ok(!(recorded + result.stdout + result.stderr).includes(value));
  }
  assert.deepEqual(fake.subjects, []);
});

test('compare --target t1scout reports pend when the v2 subject API is missing', async (t) => {
  const { casesDir, recordedDir } = authTree(t);
  const { url } = await fakeSocket(t, (req, res) => json(res, req.method === 'DELETE' ? 200 : 404, {}));
  const result = await runCompare(['--target', 't1scout', recordedDir, url], { COMPAT_CASES: casesDir, COMPAT_API_SECRET: SECRET });
  assert.equal(result.code, 0, result.stdout + result.stderr);
  assert.match(result.stdout, /pend  rt-storage-010\n +auth: list subjects answered 404/);
});
