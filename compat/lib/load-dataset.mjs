// Load and verify the generated dataset against the throwaway compose Nightscout.
// Mongo writes go through mongosh scripts (stdin); HTTP checks use the harness client.
import { createHash } from 'node:crypto';
import { createClient } from './runner.mjs';
import {
  COLLECTIONS, DATA_COLLECTIONS, DATASET_SEED, dualIdHex, generateDataset, idString, isOid,
} from './dataset.mjs';

export const COMPOSE_MONGO_URL = 'mongodb://mongo:27017/nightscout';
export const COMPOSE_NIGHTSCOUT_URL = 'http://nightscout:1337';

const LIVE_READS = {
  entries: '/api/v1/entries.json?find[date][$gte]=0&count=1000',
  treatments: '/api/v1/treatments.json?find[created_at][$gte]=1970-01-01&count=1000',
  devicestatus: '/api/v1/devicestatus.json?find[created_at][$gte]=1970-01-01&count=1000',
  profile: '/api/v1/profile.json?count=1000',
  food: '/api/v1/food.json',
  activity: '/api/v1/activity.json?find[created_at][$gte]=1970-01-01&count=1000',
};

const DELETED_READS = {
  entries: '/api/v1/entries.json?find[isValid]=false&find[date][$gte]=0&count=1000',
  treatments: '/api/v1/treatments.json?find[isValid]=false&find[created_at][$gte]=1970-01-01&count=1000',
  devicestatus: '/api/v1/devicestatus.json?find[isValid]=false&find[created_at][$gte]=1970-01-01&count=1000',
};

// Default v1 reads hide isValid:false for entries, treatments and devicestatus
// (v1-query-090), profile (v1-profile-008) and food (v1-food-001).
// /api/v1/activity is not in the v1 spec (docs/api/README.md); pinned Nightscout
// returns those documents on GET /activity.
export const V1_HIDES_SOFT_DELETED = new Set(['entries', 'treatments', 'devicestatus', 'profile', 'food']);

/** Refuse anything that is not the compose Mongo service and Nightscout database. */
export function assertComposeMongoTarget(mongoUrl) {
  let parsed;
  try {
    parsed = new URL(mongoUrl);
  } catch {
    throw new Error('refusing Mongo target: not the compose service mongo / database nightscout');
  }
  const db = parsed.pathname.replace(/^\//, '');
  if (parsed.protocol !== 'mongodb:' || parsed.hostname !== 'mongo' || db !== 'nightscout') {
    throw new Error('refusing Mongo target: not the compose service mongo / database nightscout');
  }
}

export function deriveAccessToken(secret, subjectName, subjectIdHex) {
  const name = subjectName.toLowerCase().replace(/\W/g, '').slice(0, 10);
  const digest = createHash('sha1')
    .update(createHash('sha1').update(secret).digest('hex') + subjectIdHex)
    .digest('hex');
  return `${name}-${digest.slice(0, 16)}`;
}

function liveDocs(docs) {
  return docs.filter((d) => d.isValid !== false);
}

function deletedDocs(docs) {
  return docs.filter((d) => d.isValid === false);
}

/** Summary lines: collection names, counts and `_id`s only. */
export function datasetSummary(dataset) {
  const lines = [];
  for (const name of COLLECTIONS) {
    const docs = dataset[name] ?? [];
    const ids = docs.map((d) => idString(d._id)).join(',');
    lines.push(`${name} count=${docs.length} ids=${ids}`);
  }
  return lines;
}

export function mongoExpectation(dataset, seed = DATASET_SEED) {
  const collections = {};
  for (const name of COLLECTIONS) {
    const docs = dataset[name] ?? [];
    collections[name] = {
      count: docs.length,
      deleted: deletedDocs(docs).length,
      ids: docs.map((d) => ({ form: isOid(d._id) ? 'oid' : 'str', value: idString(d._id) })),
    };
  }
  const stale = dataset.auth_subjects.find((s) => s.accessToken);
  return {
    collections,
    dual: { collection: 'entries', hex: dualIdHex(seed) },
    activityNoServerDates: true,
    staleSubjectId: stale ? idString(stale._id) : null,
  };
}

export function buildLoadScript(dataset) {
  const payload = JSON.stringify(JSON.stringify(dataset));
  return `const dataset = EJSON.parse(${payload});
const names = ${JSON.stringify(COLLECTIONS)};
for (const name of names) {
  db.getCollection(name).drop();
  const docs = dataset[name] || [];
  if (docs.length) db.getCollection(name).insertMany(docs);
  print(name + ' count=' + docs.length);
}
`;
}

export function buildMongoVerifyScript(dataset, seed = DATASET_SEED) {
  const expected = mongoExpectation(dataset, seed);
  const payload = JSON.stringify(JSON.stringify(expected));
  return `const expected = JSON.parse(${payload});
function idForm(id) {
  if (id instanceof ObjectId) return { form: 'oid', value: id.toString() };
  if (typeof id === 'string') return { form: 'str', value: id };
  return { form: typeof id, value: String(id) };
}
let failed = 0;
for (const name of Object.keys(expected.collections)) {
  const want = expected.collections[name];
  const docs = db.getCollection(name).find().toArray();
  print(name + ' count=' + docs.length);
  if (docs.length !== want.count) { print(name + ' count mismatch'); failed = 1; }
  const deleted = docs.filter((d) => d.isValid === false).length;
  if (deleted !== want.deleted) { print(name + ' deleted count mismatch'); failed = 1; }
  const got = docs.map((d) => idForm(d._id));
  for (const id of want.ids) {
    const hit = got.find((g) => g.form === id.form && g.value === id.value);
    if (!hit) { print(name + ' missing id ' + id.value); failed = 1; }
    else print(name + ' id=' + id.value);
  }
}
const dual = expected.dual;
const asOid = db.getCollection(dual.collection).find({ _id: ObjectId(dual.hex) }).toArray();
const asStr = db.getCollection(dual.collection).find({ _id: dual.hex }).toArray();
if (asOid.length !== 1 || asStr.length !== 1) { print(dual.collection + ' dual id missing ' + dual.hex); failed = 1; }
else print(dual.collection + ' dual id=' + dual.hex);
db.activity.find().forEach((d) => {
  if ('srvModified' in d || 'srvCreated' in d) { print('activity id=' + idForm(d._id).value + ' has server dates'); failed = 1; }
});
if (expected.staleSubjectId) {
  const stale = db.auth_subjects.find({ _id: ObjectId(expected.staleSubjectId) }).toArray()[0];
  if (!stale || !stale.accessToken || !stale.accessTokenDigest || !stale.digest) {
    print('auth_subjects id=' + expected.staleSubjectId + ' missing stored token fields');
    failed = 1;
  } else print('auth_subjects id=' + expected.staleSubjectId);
}
if (failed) quit(1);
`;
}

function idsOf(body) {
  if (!Array.isArray(body)) return [];
  return body.map((d) => String(d._id));
}

function fail(message) {
  throw new Error(message);
}

async function getJson(request, path, extra = {}) {
  const res = await request({ method: 'GET', path, ...extra });
  if (res.status !== 200) fail(`${path} answered ${res.status}`);
  return res.body;
}

/**
 * HTTP verification after Nightscout has loaded the inserted roles and subjects.
 * Logs collection names, counts and `_id`s only.
 * `request` may be injected (unit tests); otherwise a harness client is created.
 */
export async function verifyHttp({
  baseUrl = COMPOSE_NIGHTSCOUT_URL, secret, dataset, log = console.log, request,
} = {}) {
  request ??= createClient(baseUrl, secret);
  const status = await getJson(request, '/api/v1/status.json');
  if (status.version !== '15.0.9') fail(`status.json version ${status.version}`);
  if (status.settings?.authDefaultRoles !== 'denied') fail('status.json authDefaultRoles is not denied');
  log('status.json version=15.0.9 authDefaultRoles=denied');

  for (const name of DATA_COLLECTIONS) {
    if (name === 'settings') continue;
    const live = liveDocs(dataset[name]);
    const path = LIVE_READS[name];
    let body = await getJson(request, path);
    const seen = new Set(idsOf(body));
    for (const doc of live) {
      const id = idString(doc._id);
      if (seen.has(id) || seen.has(id.toLowerCase())) continue;
      const byId = await getJson(request, `/api/v1/${name}.json?find[_id]=${encodeURIComponent(id)}&count=10`);
      if (!idsOf(byId).some((got) => got === id || got.toLowerCase() === id.toLowerCase())) {
        fail(`${name} missing live id ${id}`);
      }
    }
    const deleted = deletedDocs(dataset[name]);
    if (V1_HIDES_SOFT_DELETED.has(name)) {
      if (Array.isArray(body) && body.some((d) => d.isValid === false)) {
        fail(`${name} default read included a soft-deleted document`);
      }
    } else {
      // Activity: default GET /api/v1/activity returns isValid:false documents.
      const seenDeleted = new Set(idsOf(body));
      for (const doc of deleted) {
        const id = idString(doc._id);
        if (!seenDeleted.has(id) && !seenDeleted.has(id.toLowerCase())) {
          fail(`${name} default read omitted a soft-deleted document ${id}`);
        }
      }
    }
    log(`${name} live count=${live.length} ids=${live.map((d) => idString(d._id)).join(',')}`);
  }

  for (const name of ['entries', 'treatments', 'devicestatus']) {
    const deleted = deletedDocs(dataset[name]);
    const body = await getJson(request, DELETED_READS[name]);
    const seen = new Set(idsOf(body));
    for (const doc of deleted) {
      const id = idString(doc._id);
      if (!seen.has(id) && !seen.has(id.toLowerCase())) fail(`${name} missing deleted id ${id}`);
    }
    log(`${name} deleted count=${deleted.length} ids=${deleted.map((d) => idString(d._id)).join(',')}`);
  }

  const roles = await getJson(request, '/api/v2/authorization/roles');
  const roleNames = new Set((Array.isArray(roles) ? roles : []).map((r) => r.name));
  for (const role of dataset.auth_roles) {
    if (!roleNames.has(role.name)) fail(`roles missing ${role.name}`);
  }
  log(`auth_roles count=${dataset.auth_roles.length} ids=${dataset.auth_roles.map((r) => idString(r._id)).join(',')}`);

  const subjects = await getJson(request, '/api/v2/authorization/subjects');
  const subjectList = Array.isArray(subjects) ? subjects : [];
  for (const subject of dataset.auth_subjects) {
    const served = subjectList.find((s) => s.name === subject.name);
    if (!served) fail(`subjects missing ${subject.name}`);
    if (served.accessToken === 'synthetic-stale-access-token') fail(`subjects id=${idString(subject._id)} served a stored token field`);
    if ('digest' in served || 'accessTokenDigest' in served) {
      fail(`subjects id=${idString(subject._id)} served a stored digest field`);
    }
  }
  log(`auth_subjects count=${dataset.auth_subjects.length} ids=${dataset.auth_subjects.map((s) => idString(s._id)).join(',')}`);

  const admin = dataset.auth_subjects.find((s) => s.roles?.includes('admin'));
  if (!admin) fail('no admin subject in dataset');
  const token = deriveAccessToken(secret, admin.name, idString(admin._id));
  const jwtBody = await getJson(request, `/api/v2/authorization/request/${encodeURIComponent(token)}`, { auth: false });
  if (!jwtBody?.token) fail('JWT exchange failed');
  const settingsRes = await request({
    method: 'GET',
    path: '/api/v3/settings?limit=100',
    auth: false,
    headers: { authorization: `Bearer ${jwtBody.token}` },
  });
  if (settingsRes.status !== 200) fail(`v3 settings answered ${settingsRes.status}`);
  const result = settingsRes.body?.result ?? settingsRes.body;
  const identifiers = new Set((Array.isArray(result) ? result : []).map((d) => d.identifier));
  for (const doc of liveDocs(dataset.settings)) {
    if (!identifiers.has(doc.identifier)) fail(`settings missing identifier ${doc.identifier}`);
  }
  log(`settings live count=${liveDocs(dataset.settings).length} ids=${liveDocs(dataset.settings).map((d) => idString(d._id)).join(',')}`);
}

export async function loadAndVerifyHttp(opts = {}) {
  assertComposeMongoTarget(opts.mongoUrl ?? COMPOSE_MONGO_URL);
  const seed = opts.seed ?? DATASET_SEED;
  const dataset = generateDataset({ seed });
  for (const line of datasetSummary(dataset)) console.log(line);
  await verifyHttp({ ...opts, dataset });
  return dataset;
}
