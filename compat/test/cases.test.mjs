import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { CASE_ID, loadCases, validateCase } from '../lib/cases.mjs';
import { assertThrowawayTarget, setupDocs } from '../lib/runner.mjs';

const compat = join(dirname(fileURLToPath(import.meta.url)), '..');
const cases = loadCases(join(compat, 'cases'));

test('validateCase reports every problem', () => {
  assert.deepEqual(validateCase({ id: 'entries-1', request: { method: 'PATCH', path: 'x' }, setup: { food: [] } }, 'other.json'), [
    'id "entries-1" is not v<N>-<area>-<NNN>[-slug]', 'file name must be entries-1.json', 'title is required',
    'request.method must be one of GET,POST,PUT,DELETE', 'request.path must start with /',
    'expect.status must be an integer', 'unknown setup key food',
  ]);
});

test('every case maps to a behaviour ID in the API spec and names unknowns that exist', () => {
  for (const c of cases) {
    const spec = readFileSync(join(compat, '..', c.spec), 'utf8');
    assert.ok(spec.includes(`| ${CASE_ID.exec(c.id)[1]} |`), `${c.id}: not in ${c.spec}`);
    for (const u of c.unknowns ?? []) assert.ok(/U-[a-z]+-\d+/.test(u), `${c.id}: bad unknown ${u}`);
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
  assert.deepEqual(setupDocs(), { entries: [], treatments: [], devicestatus: [] });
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

test('t1scout.pending and t1scout.differs together are rejected', () => {
  assert.deepEqual(validateCase({
    ...valid,
    t1scout: {
      pending: true,
      differs: { reason: 'why', decision: 'docs/adr/0003-auth-and-audit.md' },
    },
  }, 'v1-entries-001.json'), ['t1scout.pending and t1scout.differs cannot both be set']);
});

test('unknown keys under t1scout are rejected', () => {
  assert.deepEqual(validateCase({ ...valid, t1scout: { pending: true, skip: true } }, 'v1-entries-001.json'), [
    'unknown t1scout key skip',
  ]);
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
