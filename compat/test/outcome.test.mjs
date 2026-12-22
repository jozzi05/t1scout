import { test } from 'node:test';
import assert from 'node:assert/strict';
import { outcome, outcomeFailed } from '../lib/outcome.mjs';
import { diff } from '../lib/compare.mjs';

const pending = { pending: true };

test('pending realtime connect error is pending and is not failed', () => {
  const kind = outcome(pending, { error: 'rt-storage-003: could not connect to /storage' });
  assert.equal(kind, 'pending');
  assert.equal(outcomeFailed(kind), false);
});

test('pending realtime full match is stale and fails', () => {
  const response = { status: 201, ack: { success: true }, events: [{ name: 'create', payload: {} }] };
  const kind = outcome(pending, { differences: diff(response, structuredClone(response)), status: 201 });
  assert.equal(kind, 'stale');
  assert.equal(outcomeFailed(kind), true);
});

const differs = { differs: { reason: 'Anonymous reads are refused.', decision: 'docs/adr/0003-auth-and-audit.md' } };

test('unmarked match passes and is not failed', () => {
  assert.equal(outcome(undefined, { differences: [], status: 200 }), 'pass');
  assert.equal(outcomeFailed('pass'), false);
});

test('unmarked diff fails', () => {
  assert.equal(outcome(undefined, { differences: ['status: 200 ≠ 404'], status: 404 }), 'fail');
  assert.equal(outcomeFailed('fail'), true);
});

test('unmarked error fails', () => {
  assert.equal(outcome(undefined, { error: 'reset answered 404', differences: [] }), 'fail');
});

test('pending error is pending and is not failed', () => {
  assert.equal(outcome(pending, { error: 'reset answered 404', differences: [] }), 'pending');
  assert.equal(outcomeFailed('pending'), false);
});

test('pending diff is pending', () => {
  assert.equal(outcome(pending, { differences: ['status: 200 ≠ 404'], status: 404 }), 'pending');
});

test('pending match is stale and fails', () => {
  assert.equal(outcome(pending, { differences: [], status: 200 }), 'stale');
  assert.equal(outcomeFailed('stale'), true);
});

test('pending 5xx is pending', () => {
  assert.equal(outcome(pending, { differences: ['status: 200 ≠ 500'], status: 500 }), 'pending');
});

test('differs body or status diff is intended and is not failed', () => {
  assert.equal(outcome(differs, { differences: ['body[0].sgv: 1 ≠ 2'], status: 200 }), 'intended');
  assert.equal(outcome(differs, { differences: ['status: 200 ≠ 401'], status: 401 }), 'intended');
  assert.equal(outcomeFailed('intended'), false);
});

test('differs match is stale and fails', () => {
  assert.equal(outcome(differs, { differences: [], status: 200 }), 'stale');
});

test('differs error fails', () => {
  assert.equal(outcome(differs, { error: 'setup entries answered 404', differences: [] }), 'fail');
});

test('differs 5xx fails', () => {
  assert.equal(outcome(differs, { differences: ['status: 200 ≠ 503'], status: 503 }), 'fail');
});
