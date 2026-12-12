import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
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

test('the runner refuses targets that could be a real site, since cases delete all data', () => {
  for (const ok of ['http://nightscout:1337', 'http://t1scout:8080', 'http://localhost:1337', 'http://127.0.0.1', 'http://[::1]:1']) {
    assert.doesNotThrow(() => assertThrowawayTarget(ok), ok);
  }
  for (const bad of ['https://example.herokuapp.com', 'http://192.168.1.20:1337', 'http://ns.local', 'http://[2001:db8::1]:1337', 'http://[::ffff:7f00:1]']) {
    assert.throws(() => assertThrowawayTarget(bad), /refusing/, bad);
  }
});
