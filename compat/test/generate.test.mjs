import { test } from 'node:test';
import assert from 'node:assert/strict';
import { DEFAULT_START, directionFor, generate, idFor } from '../lib/generate.mjs';

test('same seed gives identical data, another seed different data', () => {
  assert.deepEqual(generate({ seed: 7 }), generate({ seed: 7 }));
  assert.notDeepEqual(generate({ seed: 7 }).entries, generate({ seed: 8 }).entries);
});

test('output is pinned: a change to the generator must be deliberate (re-record the cases)', () => {
  const { entries, treatments, devicestatus } = generate({ seed: 18, readings: 40 });
  assert.deepEqual(entries.filter((e) => e.type === 'sgv').slice(0, 4).map((e) => e.sgv), [82, 84, 93, 104]);
  assert.equal(entries.length, 42);
  assert.equal(treatments.length, 4);
  assert.equal(devicestatus.length, 7);
});

test('a day of data has every trend arrow, rising and falling', () => {
  const directions = new Set(generate({ seed: 1 }).entries.map((e) => e.direction));
  for (const d of ['DoubleUp', 'SingleUp', 'FortyFiveUp', 'Flat', 'FortyFiveDown', 'SingleDown', 'DoubleDown']) {
    assert.ok(directions.has(d), d);
  }
});

test('entries are plausible and consistent', () => {
  const { entries } = generate({ seed: 3 });
  const sgvs = entries.filter((e) => e.type === 'sgv');
  assert.equal(sgvs.length, 288);
  assert.deepEqual(new Set(entries.map((e) => e.type)), new Set(['sgv', 'mbg', 'cal']));
  sgvs.forEach((e, i) => {
    assert.ok(e.sgv >= 40 && e.sgv <= 400, `sgv ${e.sgv}`);
    assert.equal(e.date, DEFAULT_START + i * 300000);
    assert.equal(e.dateString, new Date(e.date).toISOString());
    if (i > 0) assert.equal(e.delta, e.sgv - sgvs[i - 1].sgv);
  });
});

test('ids are unique 24-hex strings', () => {
  const g = generate({ seed: 0xffffffff });
  const ids = [...g.entries, ...g.treatments, ...g.devicestatus].map((d) => d._id);
  assert.ok(ids.every((id) => /^[0-9a-f]{24}$/.test(id)));
  assert.equal(new Set(ids).size, ids.length);
  assert.equal(idFor('entries', 18, 5), 'e10000001200000000000005');
});

test('treatments and devicestatus have the fields uploaders send', () => {
  const { treatments, devicestatus } = generate({ seed: 2 });
  assert.deepEqual(new Set(treatments.map((t) => t.eventType)), new Set(['Meal Bolus', 'Correction Bolus', 'Temp Basal']));
  assert.ok(treatments.every((t) => !Number.isNaN(Date.parse(t.created_at))));
  assert.ok(devicestatus.every((d) => d.uploader.battery > 0 && d.pump.reservoir > 0 && 'iob' in d.openaps.iob));
});

test('direction thresholds', () => {
  assert.deepEqual([-4, -3, -1.5, 0, 1.5, 3, 4].map(directionFor),
    ['DoubleDown', 'SingleDown', 'FortyFiveDown', 'Flat', 'FortyFiveUp', 'SingleUp', 'DoubleUp']);
});
