import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { CASE_ID, loadCases, validateCase } from '../lib/cases.mjs';
import { assertThrowawayTarget, setupDocs } from '../lib/runner.mjs';
import { outcome } from '../lib/outcome.mjs';

const compat = join(dirname(fileURLToPath(import.meta.url)), '..');
const cases = loadCases(join(compat, 'cases'));
const realtime = {
  id: 'rt-storage-003-ack', title: 'Subscribe', spec: 'docs/api/realtime.md',
  socket: { namespace: '/storage', timeoutMs: 5000, subscribe: { event: 'subscribe', payload: { collections: ['entries'] } } },
};

test('validateCase accepts an rt-storage case with socket and v3 request', () => {
  assert.deepEqual(validateCase(realtime), []);
  assert.deepEqual(validateCase({
    ...realtime, request: { method: 'POST', path: '/api/v3/entries' },
    expect: { status: 201, events: [{ name: 'create' }] },
  }), []);
});

test('validateCase rejects rt id that is not rt-<area>-<NNN>', () => {
  for (const id of ['rt-other-001', 'rt-storage-1', 'rt-storage-1234', 'rt-alarm-001-']) {
    assert.match(validateCase({ ...realtime, id })[0], /not rt-/);
  }
});

test('realtime credentials cannot be literal case fields', () => {
  const subscribe = { event: 'subscribe', payload: { accessToken: 'synthetic' } };
  const request = { method: 'GET', path: '/', headers: { Authorization: 'Bearer ${jwt}' } };
  const c = { ...realtime, auth: { subject: 'compat-phone', roles: ['admin'] }, request, expect: { status: 200 } };
  assert.deepEqual(validateCase(c), []);
  assert.deepEqual(validateCase({ ...c, socket: { ...c.socket, subscribe } }),
    ['realtime credentials must be supplied at runtime']);
});

test('validateCase checks the runtime auth subject and where it may be used', () => {
  const request = { method: 'POST', path: '/api/v3/entries', headers: { Authorization: 'Bearer ${jwt}' } };
  const c = { ...realtime, request, expect: { status: 201 } };
  assert.deepEqual(validateCase(c), ['Bearer ${jwt} requires auth']);
  assert.deepEqual(validateCase({ ...c, auth: { subject: 'Compat Phone', roles: [] } }),
    ['auth.subject must be a lower-case name', 'auth.roles must be a non-empty array of role names']);
  assert.deepEqual(validateCase({ ...c, auth: { subject: 'compat-phone', roles: ['admin'], token: 'x' } }),
    ['auth must be {subject, roles}']);
  assert.deepEqual(validateCase({
    id: 'v1-entries-001', title: 'x', request: { method: 'GET', path: '/' }, expect: { status: 200 },
    auth: { subject: 'compat-phone', roles: [] },
  }), ['auth.roles must be a non-empty array of role names']);
});

test('validateCase rejects socket.namespace that is not /, /storage, or /alarm', () => {
  assert.deepEqual(validateCase({ ...realtime, socket: { namespace: '/other' } }),
    ['socket.namespace must be /, /storage or /alarm']);
});

test('validateCase checks socket fields, event names and the optional HTTP pair', () => {
  assert.deepEqual(validateCase({ ...realtime, socket: undefined }), ['socket must be an object']);
  assert.deepEqual(validateCase({
    ...realtime, socket: { namespace: '/', timeoutMs: 0, subscribe: {} },
    request: { method: 'GET', path: '/' }, expect: { events: [{}] },
  }), [
    'socket.timeoutMs must be a positive 32-bit integer', 'socket.subscribe requires an event and a payload object',
    'expect.events must be an array of named events', 'expect.status must be an integer',
  ]);
});

test('validateCase reports every problem', () => {
  assert.deepEqual(validateCase({ id: 'entries-1', request: { method: 'PATCH', path: 'x' }, setup: { food: [] } }, 'other.json'), [
    'id "entries-1" is not v<N>-<area>-<NNN>[-slug]', 'file name must be entries-1.json', 'title is required',
    'request.method must be one of GET,POST,PUT,DELETE,OPTIONS', 'request.path must start with /',
    'expect.status must be an integer', 'unknown setup key food',
  ]);
});

test('every case maps to a behaviour ID in the API spec and names unknowns that exist', () => {
  for (const c of [...cases, realtime]) {
    if (c.id.startsWith('rt-')) assert.equal(c.spec, 'docs/api/realtime.md');
    const spec = readFileSync(join(compat, '..', c.spec), 'utf8');
    assert.ok(spec.includes(`| ${CASE_ID.exec(c.id)[1]} |`), `${c.id}: not in ${c.spec}`);
    for (const u of c.unknowns ?? []) assert.ok(/^U-[a-z0-9]+-\d+$/.test(u), `${c.id}: bad unknown ${u}`);
  }
});

test('every case has a recording from the pinned Nightscout', () => {
  for (const c of cases) assert.ok(existsSync(join(compat, 'recorded', 'nightscout-15.0.9', `${c.id}.json`)), c.id);
});

test('setupDocs combines generated and inline documents per collection', () => {
  const docs = setupDocs({ generated: { seed: 1, readings: 2, collections: ['entries'] }, treatments: [{ x: 1 }] });
  assert.equal(docs.entries.length, 3); // cal + 2 sgv
  assert.deepEqual(docs.treatments, [{ x: 1 }]);
  assert.deepEqual(docs.devicestatus, []);
  assert.deepEqual(docs.activity, []);
  assert.deepEqual(setupDocs(), { entries: [], treatments: [], devicestatus: [], profile: [], activity: [] });
});

test('setupDocs returns literal activity documents and never generates them', () => {
  const activity = [{ type: 'hr-bpm', bpm: 70, enteredBy: 'synthetic-tester' }];
  assert.deepEqual(setupDocs({ activity }).activity, activity);
  assert.deepEqual(setupDocs({ generated: { seed: 1, readings: 2 } }).activity, []);
});

test('validateCase accepts setup.activity in the shape of v1-activity-001', () => {
  assert.deepEqual(validateCase({
    id: 'v1-activity-001',
    title: 'Reporter window',
    spec: 'docs/api/v1/activity.md',
    setup: {
      activity: [{
        _id: '65a4f00000000000000000a1',
        type: 'hr-bpm',
        created_at: '2026-01-15T08:00:00.000Z',
        bpm: 70,
        enteredBy: 'synthetic-tester',
      }],
    },
    request: {
      method: 'GET',
      path: '/api/v1/activity.json?find[created_at][$gte]=2026-01-15T00:00:00.000Z&find[created_at][$lte]=2026-01-16T00:00:00.000Z&count=100000',
    },
    expect: { status: 200 },
    t1scout: { pending: true },
  }, 'v1-activity-001.json'), []);
});

test('validateCase still rejects setup.food and activity in setup.generated.collections', () => {
  assert.deepEqual(validateCase({
    ...valid, setup: { food: [] },
  }, 'v1-entries-001.json'), ['unknown setup key food']);
  assert.deepEqual(validateCase({
    ...valid, setup: { generated: { seed: 1, readings: 2, collections: ['activity'] } },
  }, 'v1-entries-001.json'), [
    'setup.generated.collections must list only entries, treatments, and devicestatus',
  ]);
});

const valid = {
  id: 'v1-entries-001', title: 't', request: { method: 'GET', path: '/api/v1/entries.json' }, expect: { status: 200 },
};

test('t1scout.pending must be true', () => {
  assert.deepEqual(validateCase({ ...valid, t1scout: { pending: true } }, 'v1-entries-001.json'), []);
  assert.deepEqual(validateCase({ ...valid, t1scout: { pending: false } }, 'v1-entries-001.json'), [
    't1scout.pending must be true',
  ]);
});

test('t1scout.differs needs a non-empty reason and a repo-relative docs/ decision path', () => {
  assert.deepEqual(validateCase({
    ...valid,
    t1scout: { differs: { reason: 'Anonymous reads are refused.', decision: 'docs/adr/0003-auth-and-audit.md' } },
  }, 'v1-entries-001.json'), []);
  assert.deepEqual(validateCase({
    ...valid, t1scout: { differs: { reason: '', decision: 'docs/adr/0003-auth-and-audit.md' } },
  }, 'v1-entries-001.json'), ['t1scout.differs.reason must be a non-empty string']);
  assert.deepEqual(validateCase({
    ...valid, t1scout: { differs: { reason: 'why', decision: '' } },
  }, 'v1-entries-001.json'), ['t1scout.differs.decision must be a non-empty string']);
  assert.deepEqual(validateCase({
    ...valid, t1scout: { differs: { reason: 'why', decision: '/etc/passwd' } },
  }, 'v1-entries-001.json'), ['t1scout.differs.decision must be a repo-relative docs/ path']);
  assert.deepEqual(validateCase({
    ...valid, t1scout: { differs: { reason: 'why', decision: 'docs/../secret.md' } },
  }, 'v1-entries-001.json'), ['t1scout.differs.decision must be a repo-relative docs/ path']);
  assert.deepEqual(validateCase({
    ...valid, t1scout: { differs: { reason: 'why', decision: 'README.md' } },
  }, 'v1-entries-001.json'), ['t1scout.differs.decision must be a repo-relative docs/ path']);
});

test('loadCases accepts a differs case when the decision file is not on disk', () => {
  const root = mkdtempSync(join(tmpdir(), 'compat-differs-'));
  const casesDir = join(root, 'cases');
  mkdirSync(casesDir);
  writeFileSync(join(casesDir, 'v1-entries-001.json'), `${JSON.stringify({
    ...valid,
    t1scout: { differs: { reason: 'Anonymous reads are refused.', decision: 'docs/adr/does-not-exist.md' } },
  }, null, 2)}\n`);
  try {
    const loaded = loadCases(casesDir);
    assert.equal(loaded.length, 1);
    assert.equal(loaded[0].t1scout.differs.decision, 'docs/adr/does-not-exist.md');
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('t1scout.pending with t1scout.differs is valid: pending now, an intended difference once un-pended', () => {
  const markers = { pending: true, differs: { reason: 'why', decision: 'docs/adr/0003-auth-and-audit.md' } };
  assert.deepEqual(validateCase({ ...valid, t1scout: markers }, 'v1-entries-001.json'), []);
  assert.equal(outcome(markers, { differences: ['status: 401 ≠ 200'], status: 200 }), 'pending');
  assert.equal(outcome(markers, { error: 'auth: list subjects answered 404' }), 'pending');
});

test('unknown keys under t1scout are rejected', () => {
  assert.deepEqual(validateCase({ ...valid, t1scout: { pending: true, skip: true } }, 'v1-entries-001.json'), [
    'unknown t1scout key skip',
  ]);
});

test('activity cases load with unique ids, matching file names, pending markers, spec rows and recordings', () => {
  const activity = cases.filter((c) => c.id.startsWith('v1-activity-'));
  assert.ok(activity.length > 0);
  const ids = activity.map((c) => c.id);
  assert.equal(new Set(ids).size, ids.length);
  for (const c of activity) {
    assert.deepEqual(validateCase(c, `${c.id}.json`), [], c.id);
    assert.equal(c.t1scout?.pending, true, c.id);
    const spec = readFileSync(join(compat, '..', c.spec), 'utf8');
    assert.ok(spec.includes(`| ${CASE_ID.exec(c.id)[1]} |`), `${c.id}: not in ${c.spec}`);
    assert.ok(existsSync(join(compat, 'recorded', 'nightscout-15.0.9', `${c.id}.json`)), c.id);
  }
});

test('profile cases are pending, in the spec, recorded, and never seed a soft-deleted profile', () => {
  const profile = cases.filter((c) => c.id.startsWith('v1-profile-'));
  assert.ok(profile.length > 0);
  const ids = profile.map((c) => c.id);
  assert.equal(new Set(ids).size, ids.length);
  for (const c of profile) {
    assert.deepEqual(validateCase(c, `${c.id}.json`), [], c.id);
    assert.equal(c.t1scout?.pending, true, c.id);
    const spec = readFileSync(join(compat, '..', c.spec), 'utf8');
    assert.ok(spec.includes(`| ${CASE_ID.exec(c.id)[1]} |`), `${c.id}: not in ${c.spec}`);
    assert.ok(existsSync(join(compat, 'recorded', 'nightscout-15.0.9', `${c.id}.json`)), c.id);
    // The reset lists /profile, which hides isValid:false, so such a profile would survive into the next case.
    assert.equal((c.setup?.profile ?? []).some((d) => d.isValid === false), false, c.id);
  }
});

test('every loaded case is valid and every t1scout.decision path exists', () => {
  for (const c of cases) {
    assert.deepEqual(validateCase(c, `${c.id}.json`), [], c.id);
    if (c.t1scout?.differs?.decision) {
      assert.ok(existsSync(join(compat, '..', c.t1scout.differs.decision)), c.t1scout.differs.decision);
    }
  }
});

test('the runner refuses targets that could be a real site, since cases delete all data', () => {
  for (const ok of ['http://nightscout:1337', 'http://t1scout:8080', 'http://localhost:1337', 'http://127.0.0.1', 'http://[::1]:1']) {
    assert.doesNotThrow(() => assertThrowawayTarget(ok), ok);
  }
  for (const bad of ['https://example.herokuapp.com', 'http://192.168.1.20:1337', 'http://ns.local', 'http://[2001:db8::1]:1337', 'http://[::ffff:7f00:1]']) {
    assert.throws(() => assertThrowawayTarget(bad), /refusing/, bad);
  }
});
