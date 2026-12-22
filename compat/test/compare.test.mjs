import { test } from 'node:test';
import assert from 'node:assert/strict';
import { diff, normalise, report } from '../lib/compare.mjs';

const res = (body, status = 200) => ({ status, headers: { 'content-type': 'application/json' }, body });

test('normalise numbers unknown ids by first appearance and keeps known ones', () => {
  const body = [
    { _id: 'AAAAAAAAAAAAAAAAAAAAAAAA', ref: { _id: 'bbbbbbbbbbbbbbbbbbbbbbbb' } },
    { _id: 'aaaaaaaaaaaaaaaaaaaaaaaa' },
    { _id: 'AAAAAAAAAAAAAAAAAAAAAAAA' },
    { _id: 'not-hex-id' },
  ];
  const out = normalise(res(body), { knownIds: new Set(['aaaaaaaaaaaaaaaaaaaaaaaa']) });
  assert.deepEqual(out.body, [
    { _id: 'AAAAAAAAAAAAAAAAAAAAAAAA', ref: { _id: '<id:1>' } },
    { _id: 'aaaaaaaaaaaaaaaaaaaaaaaa' },
    { _id: 'AAAAAAAAAAAAAAAAAAAAAAAA' },
    { _id: 'not-hex-id' },
  ]);
});

test('normalise replaces server timestamps and ignored keys at any depth', () => {
  const out = normalise(res({ srvModified: 1, nested: [{ srvCreated: 2, description: { x: 1 } }], srvCreated: null }),
    { ignoreKeys: ['description'] });
  assert.deepEqual(out.body, {
    srvModified: '<server-time>', nested: [{ srvCreated: '<server-time>', description: '<ignored>' }], srvCreated: null,
  });
});

test('normalise leaves text bodies and status alone', () => {
  assert.deepEqual(normalise(res('"a"\t1', 304)), res('"a"\t1', 304));
});

test('diff is empty for equal responses regardless of key order', () => {
  assert.deepEqual(diff(res([{ a: 1, b: 2 }]), res([{ b: 2, a: 1 }])), []);
});

test('diff names the path, both values, missing fields and length changes', () => {
  const left = res([{ sgv: 120, direction: 'Flat' }, { sgv: 118 }]);
  const right = { ...res([{ sgv: 121 }], 201), headers: { 'content-type': 'text/plain' } };
  assert.deepEqual(diff(left, right), [
    'status: 200 ≠ 201',
    'headers.content-type: "application/json" ≠ "text/plain"',
    'body: length 2 ≠ 1',
    'body[0].sgv: 120 ≠ 121',
    'body[0].direction: "Flat" ≠ (missing)',
  ]);
});

test('diff reports text bodies line by line', () => {
  assert.deepEqual(diff(res('a\r\nb\r\nc'), res('a\r\nB\r\nc')), ['body line 2: "b" ≠ "B"']);
  assert.deepEqual(diff(res('a\r\nb'), res('a')), ['body: 2 lines ≠ 1 lines', 'body line 2: "b" ≠ (missing)']);
});

test('diff tells a JSON body from the same text', () => {
  assert.deepEqual(diff(res([]), res('[]')), ['body: [] ≠ "[]"']);
});

test('report shows each case, its differences and a summary', () => {
  const text = report([
    { id: 'v1-entries-001', differences: [] },
    { id: 'v1-entries-002', differences: ['body[0].sgv: 1 ≠ 2'] },
    { id: 'v1-entries-003', differences: [], error: 'no recording x.json' },
  ], 'left', 'right');
  assert.equal(text, [
    'Comparing left (left) with right (right)',
    'ok    v1-entries-001',
    'DIFF  v1-entries-002',
    '        body[0].sgv: 1 ≠ 2',
    'ERROR v1-entries-003: no recording x.json',
    '1 passed, 2 failed, 3 cases',
  ].join('\n'));
});

test('report prints pend, xdiff and STALE and does not count pending or intended as failed', () => {
  const text = report([
    { id: 'v1-entries-001', differences: [], outcome: 'pass' },
    { id: 'v1-entries-002', differences: ['status: 200 ≠ 404'], outcome: 'pending' },
    { id: 'v1-entries-003', differences: [], error: 'reset answered 404', outcome: 'pending' },
    { id: 'v1-entries-006', differences: ['status: 200 ≠ 401'], outcome: 'intended' },
    { id: 'v1-entries-008', differences: [], outcome: 'stale' },
    { id: 'v1-entries-014', differences: ['body: [] ≠ {}'], outcome: 'fail' },
  ], 'recorded', 'http://t1scout:1337');
  assert.equal(text, [
    'Comparing recorded (left) with http://t1scout:1337 (right)',
    'ok    v1-entries-001',
    'pend  v1-entries-002',
    '        status: 200 ≠ 404',
    'pend  v1-entries-003',
    '        reset answered 404',
    'xdiff v1-entries-006',
    '        status: 200 ≠ 401',
    'STALE v1-entries-008',
    'DIFF  v1-entries-014',
    '        body: [] ≠ {}',
    '1 passed, 2 pending, 1 intended, 2 failed, 6 cases',
  ].join('\n'));
});
