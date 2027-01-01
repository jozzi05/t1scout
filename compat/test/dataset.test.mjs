import { test } from 'node:test';
import assert from 'node:assert/strict';
import { generate } from '../lib/generate.mjs';
import {
  COLLECTIONS, DATA_COLLECTIONS, DATASET_SEED, dualIdHex, generateDataset, idString, isOid,
} from '../lib/dataset.mjs';
import {
  assertComposeMongoTarget, COMPOSE_MONGO_URL, datasetSummary, verifyHttp, V1_HIDES_SOFT_DELETED,
} from '../lib/load-dataset.mjs';

const HEX24 = /^[0-9a-f]{24}$/;
const PLACEHOLDER_SECRET = 'local-compat-placeholder-secret-32';

function walkStrings(value, visit) {
  if (typeof value === 'string') visit(value);
  else if (Array.isArray(value)) value.forEach((v) => walkStrings(v, visit));
  else if (value && typeof value === 'object') Object.values(value).forEach((v) => walkStrings(v, visit));
}

function ordinarySgv(dataset) {
  return dataset.entries.filter((e) => e.type === 'sgv' && typeof e.date === 'number' && isOid(e._id)
    && HEX24.test(e._id.$oid) && e._id.$oid.startsWith('e1')).map((e) => e.sgv);
}

test('same seed gives identical dataset; another seed changes ordinary sgv', () => {
  assert.deepEqual(generateDataset({ seed: 202 }), generateDataset({ seed: 202 }));
  assert.notDeepEqual(ordinarySgv(generateDataset({ seed: 202 })), ordinarySgv(generateDataset({ seed: 203 })));
});

test('seed 202 is pinned: collection counts and a few ordinary sgv values', () => {
  const dataset = generateDataset({ seed: DATASET_SEED });
  assert.deepEqual(Object.fromEntries(COLLECTIONS.map((c) => [c, dataset[c].length])), {
    entries: 32, treatments: 10, devicestatus: 8, profile: 3, food: 8, activity: 4, settings: 3,
    auth_roles: 4, auth_subjects: 4,
  });
  assert.deepEqual(ordinarySgv(dataset).slice(0, 4), [73, 77, 84, 94]);
});

test('every storage collection is present and non-empty', () => {
  const dataset = generateDataset({ seed: 202 });
  assert.deepEqual(Object.keys(dataset), COLLECTIONS);
  for (const name of COLLECTIONS) assert.ok(dataset[name].length > 0, name);
});

test('every data collection has identifier, server-date and soft-delete variants', () => {
  const dataset = generateDataset({ seed: 202 });
  for (const name of DATA_COLLECTIONS) {
    const docs = dataset[name];
    assert.ok(docs.some((d) => typeof d.identifier === 'string' && d.identifier.length > 0), `${name} identifier`);
    assert.ok(docs.some((d) => d.identifier === undefined), `${name} no identifier`);
    assert.ok(docs.some((d) => d.isValid === false), `${name} isValid false`);
    if (name === 'activity') {
      assert.ok(docs.every((d) => d.srvModified === undefined && d.srvCreated === undefined), 'activity dates');
    } else {
      assert.ok(docs.some((d) => typeof d.srvModified === 'number' && typeof d.srvCreated === 'number'), `${name} srv`);
      assert.ok(docs.some((d) => d.srvModified === undefined && d.srvCreated === undefined), `${name} no srv`);
    }
  }
});

test('_id forms include ObjectId, hex strings, non-hex, and a dual pair', () => {
  const dataset = generateDataset({ seed: 202 });
  const dataDocs = DATA_COLLECTIONS.flatMap((c) => dataset[c]);
  assert.ok(dataDocs.some((d) => isOid(d._id) && HEX24.test(d._id.$oid)));
  assert.ok(dataDocs.some((d) => typeof d._id === 'string' && HEX24.test(d._id)));
  assert.ok(dataDocs.some((d) => typeof d._id === 'string' && /^[0-9A-F]{24}$/.test(d._id)));
  assert.ok(dataDocs.some((d) => typeof d._id === 'string' && !/^[0-9a-fA-F]{24}$/.test(d._id)));
  const dual = dualIdHex(202);
  assert.ok(dataset.entries.some((d) => isOid(d._id) && d._id.$oid === dual));
  assert.ok(dataset.entries.some((d) => d._id === dual));
});

test('shape edge cases: unknown field, nested object, array, null, HTML markup', () => {
  const dataset = generateDataset({ seed: 202 });
  const dataDocs = DATA_COLLECTIONS.flatMap((c) => dataset[c]);
  assert.ok(dataDocs.some((d) => 'unknownField' in d));
  assert.ok(dataDocs.some((d) => d.nested && typeof d.nested === 'object' && !Array.isArray(d.nested)));
  assert.ok(dataDocs.some((d) => Array.isArray(d.tags)));
  assert.ok(dataDocs.some((d) => d.missing === null || d.extra === null));
  const html = [];
  walkStrings(dataset.settings, (s) => { if (/<[^>]+>/.test(s)) html.push(s); });
  walkStrings(dataset.treatments, (s) => { if (/<[^>]+>/.test(s)) html.push(s); });
  assert.ok(html.length >= 2);
  assert.ok(dataDocs.some((d) => d.subject && d.modifiedBy));
});

test('collection-specific stored shapes from the migration spec', () => {
  const dataset = generateDataset({ seed: 202 });
  assert.ok(dataset.entries.some((e) => typeof e.date === 'string'));
  assert.ok(dataset.entries.some((e) => e.type === 'sgv' && typeof e.sgv === 'number'));
  assert.deepEqual(new Set(dataset.entries.map((e) => e.type)), new Set(['sgv', 'mbg', 'cal']));
  assert.ok(dataset.treatments.some((t) => typeof t.carbs === 'string' && typeof t.insulin === 'string'));
  assert.ok(dataset.treatments.some((t) => t.carbs === undefined && t.insulin === undefined));
  assert.ok(dataset.treatments.some((t) => t.glucose === 5.6 && t.glucoseType === 'Finger' && t.units === 'mmol'));
  assert.ok(dataset.treatments.some((t) => t.syncIdentifier && t.uuid));
  const units = dataset.profile.map((p) => p.store.synthetic.units);
  assert.ok(units.includes('mg/dl') && units.includes('mmol'));
  assert.ok(dataset.food.some((f) => typeof f.hidden === 'string' && typeof f.position === 'string'));
  assert.ok(dataset.food.some((f) => typeof f.hidden === 'boolean' && typeof f.position === 'number'));
  assert.deepEqual(new Set(dataset.food.map((f) => f.type)), new Set(['food', 'quickpick']));
  assert.ok(dataset.food.some((f) => f.gi === 'NaN'));
  assert.ok(dataset.food.some((f) => f.position === '99999'));
  assert.ok(dataset.devicestatus.some((d) => d.openaps && d.loop && d.pump && d.uploader));
});

test('activity has no server dates; settings include aaps and aaps-state', () => {
  const dataset = generateDataset({ seed: 202 });
  assert.ok(dataset.activity.every((d) => !('srvModified' in d) && !('srvCreated' in d)));
  const ids = dataset.settings.map((d) => d.identifier);
  assert.ok(ids.includes('aaps') && ids.includes('aaps-state'));
  assert.ok(dataset.settings.some((d) => d.srvModified === undefined));
});

test('roles cover built-in name, aaps-client, legacy-careportal and a no-grant permission', () => {
  const roles = generateDataset({ seed: 202 }).auth_roles;
  assert.ok(roles.some((r) => r.name === 'readable'));
  assert.ok(roles.some((r) => r.name === 'aaps-client'));
  assert.ok(roles.some((r) => r.name === 'legacy-careportal'));
  assert.ok(roles.some((r) => r.permissions.includes('api:pebble:read')));
  assert.ok(roles.every((r) => isOid(r._id) && r.notes && r.created_at));
});

test('subjects cover built-in, stored and missing roles, and leftover token fields', () => {
  const subjects = generateDataset({ seed: 202 }).auth_subjects;
  assert.ok(subjects.every((s) => isOid(s._id)));
  assert.ok(subjects.some((s) => s.roles.includes('admin')));
  assert.ok(subjects.some((s) => s.roles.includes('aaps-client')));
  assert.ok(subjects.some((s) => s.roles.includes('role-that-does-not-exist')));
  assert.ok(subjects.some((s) => s.accessToken && s.accessTokenDigest && s.digest));
});

test('ordinary documents keep uploader fields; every _id is $oid or a non-empty string', () => {
  const seed = 202;
  const dataset = generateDataset({ seed });
  const ordinary = generate({ seed, readings: 24 });
  for (const e of ordinary.entries) {
    const found = dataset.entries.find((d) => isOid(d._id) && d._id.$oid === e._id);
    assert.ok(found, e._id);
    assert.equal(found.type, e.type);
    assert.equal(found.date, e.date);
  }
  for (const t of ordinary.treatments) {
    const found = dataset.treatments.find((d) => isOid(d._id) && d._id.$oid === t._id);
    assert.ok(found, t._id);
    assert.equal(found.eventType, t.eventType);
    assert.equal(found.created_at, t.created_at);
  }
  for (const d of ordinary.devicestatus) {
    const found = dataset.devicestatus.find((x) => isOid(x._id) && x._id.$oid === d._id);
    assert.ok(found, d._id);
    assert.equal(found.created_at, d.created_at);
    assert.equal(found.device, d.device);
  }
  for (const name of COLLECTIONS) {
    for (const doc of dataset[name]) {
      if (isOid(doc._id)) assert.match(doc._id.$oid, /^[0-9a-f]{24}$/);
      else assert.ok(typeof doc._id === 'string' && doc._id.length > 0, idString(doc._id));
    }
  }
});

test('dataset strings are synthetic: no URL, Mongo URI, or compose API secret', () => {
  const dataset = generateDataset({ seed: 202 });
  walkStrings(dataset, (s) => {
    assert.equal(/https?:\/\//i.test(s), false, s);
    assert.equal(s.includes('mongodb://'), false, s);
    assert.equal(s.includes(PLACEHOLDER_SECRET), false, s);
  });
  for (const e of dataset.entries) {
    if (e.device) assert.match(e.device, /^synthetic-/);
  }
  for (const t of dataset.treatments) {
    if (t.enteredBy) assert.equal(t.enteredBy, 'synthetic');
  }
});

test('the loader refuses a Mongo target that is not compose mongo/nightscout', () => {
  assert.doesNotThrow(() => assertComposeMongoTarget(COMPOSE_MONGO_URL));
  for (const bad of [
    'mongodb://localhost:27017/nightscout',
    'mongodb://mongo:27017/other',
    'mongodb://example.com:27017/nightscout',
    'http://mongo:27017/nightscout',
  ]) {
    assert.throws(() => assertComposeMongoTarget(bad), /refusing/);
  }
});

test('dataset summary lines contain collection names, counts and ids only', () => {
  const dataset = generateDataset({ seed: 202 });
  const lines = datasetSummary(dataset);
  assert.equal(lines.length, COLLECTIONS.length);
  const text = lines.join('\n');
  assert.equal(text.includes('sgv'), false);
  assert.equal(text.includes('synthetic note'), false);
  assert.equal(text.includes('synthetic-stale-access-token'), false);
  assert.equal(text.includes(PLACEHOLDER_SECRET), false);
  for (const name of COLLECTIONS) assert.match(text, new RegExp(`${name} count=${dataset[name].length}`));
});

function served(doc) {
  return { ...doc, _id: idString(doc._id) };
}

function v1Docs(dataset, name, { includeDeleted }) {
  const docs = dataset[name].map(served);
  return includeDeleted ? docs : docs.filter((d) => d.isValid !== false);
}

/** Fake Nightscout HTTP: v1 default reads follow V1_HIDES_SOFT_DELETED; activity returns deleted docs. */
function fakeNightscout(dataset, { defaultRead } = {}) {
  return async ({ path }) => {
    if (path === '/api/v1/status.json') {
      return { status: 200, body: { version: '15.0.9', settings: { authDefaultRoles: 'denied' } } };
    }
    const v1 = path.match(/^\/api\/v1\/(\w+)\.json(?:\?(.*))?$/);
    if (v1) {
      const name = v1[1];
      const query = new URLSearchParams(v1[2] ?? '');
      if (query.get('find[isValid]') === 'false') {
        return { status: 200, body: dataset[name].filter((d) => d.isValid === false).map(served) };
      }
      const findId = query.get('find[_id]');
      if (findId) {
        const hide = V1_HIDES_SOFT_DELETED.has(name);
        const hit = dataset[name].filter((d) => {
          const id = idString(d._id);
          if (id !== findId && id.toLowerCase() !== findId.toLowerCase()) return false;
          return !(hide && d.isValid === false);
        }).map(served);
        return { status: 200, body: hit };
      }
      if (defaultRead?.[name]) return { status: 200, body: defaultRead[name] };
      const includeDeleted = !V1_HIDES_SOFT_DELETED.has(name);
      return { status: 200, body: v1Docs(dataset, name, { includeDeleted }) };
    }
    if (path === '/api/v2/authorization/roles') {
      return { status: 200, body: dataset.auth_roles.map((r) => ({ name: r.name })) };
    }
    if (path === '/api/v2/authorization/subjects') {
      return { status: 200, body: dataset.auth_subjects.map((s) => ({ name: s.name })) };
    }
    if (path.startsWith('/api/v2/authorization/request/')) {
      return { status: 200, body: { token: 'synthetic-jwt' } };
    }
    if (path.startsWith('/api/v3/settings')) {
      const live = dataset.settings.filter((d) => d.isValid !== false).map(served);
      return { status: 200, body: { result: live } };
    }
    return { status: 404, body: { message: path } };
  };
}

test('verifyHttp accepts Nightscout default reads: hide deleted except activity', async () => {
  const dataset = generateDataset({ seed: 202 });
  await verifyHttp({
    secret: PLACEHOLDER_SECRET, dataset, log: () => {}, request: fakeNightscout(dataset),
  });
});

test('verifyHttp rejects a default entries read that includes a soft-deleted document', async () => {
  const dataset = generateDataset({ seed: 202 });
  const request = fakeNightscout(dataset, {
    defaultRead: { entries: dataset.entries.map(served) },
  });
  await assert.rejects(
    () => verifyHttp({ secret: PLACEHOLDER_SECRET, dataset, log: () => {}, request }),
    /entries default read included a soft-deleted document/,
  );
});

test('verifyHttp rejects a default treatments read that includes a soft-deleted document', async () => {
  const dataset = generateDataset({ seed: 202 });
  const request = fakeNightscout(dataset, {
    defaultRead: { treatments: dataset.treatments.map(served) },
  });
  await assert.rejects(
    () => verifyHttp({ secret: PLACEHOLDER_SECRET, dataset, log: () => {}, request }),
    /treatments default read included a soft-deleted document/,
  );
});

test('verifyHttp rejects a default devicestatus read that includes a soft-deleted document', async () => {
  const dataset = generateDataset({ seed: 202 });
  const request = fakeNightscout(dataset, {
    defaultRead: { devicestatus: dataset.devicestatus.map(served) },
  });
  await assert.rejects(
    () => verifyHttp({ secret: PLACEHOLDER_SECRET, dataset, log: () => {}, request }),
    /devicestatus default read included a soft-deleted document/,
  );
});

test('verifyHttp rejects a default profile read that includes a soft-deleted document', async () => {
  const dataset = generateDataset({ seed: 202 });
  const request = fakeNightscout(dataset, {
    defaultRead: { profile: dataset.profile.map(served) },
  });
  await assert.rejects(
    () => verifyHttp({ secret: PLACEHOLDER_SECRET, dataset, log: () => {}, request }),
    /profile default read included a soft-deleted document/,
  );
});

test('verifyHttp rejects a default food read that includes a soft-deleted document', async () => {
  const dataset = generateDataset({ seed: 202 });
  const request = fakeNightscout(dataset, {
    defaultRead: { food: dataset.food.map(served) },
  });
  await assert.rejects(
    () => verifyHttp({ secret: PLACEHOLDER_SECRET, dataset, log: () => {}, request }),
    /food default read included a soft-deleted document/,
  );
});

test('verifyHttp rejects a default activity read that omits a soft-deleted document', async () => {
  const dataset = generateDataset({ seed: 202 });
  const request = fakeNightscout(dataset, {
    defaultRead: { activity: dataset.activity.filter((d) => d.isValid !== false).map(served) },
  });
  await assert.rejects(
    () => verifyHttp({ secret: PLACEHOLDER_SECRET, dataset, log: () => {}, request }),
    /activity default read omitted a soft-deleted document/,
  );
});
