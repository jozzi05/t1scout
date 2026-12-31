// Executes cases against a live server over HTTP and Socket.IO.
import { createHash } from 'node:crypto';
import { generate } from './generate.mjs';
import { assertRecordable, normalise } from './compare.mjs';
import { collectEvents, connectNamespace } from './socket.mjs';
import { bootstrapAuth, removeSubject, withCredentials } from './auth.mjs';

const COLLECTIONS = ['entries', 'treatments', 'devicestatus'];
// Seeded with one literal-array POST /api/v1/<name>; profile is never generated.
const SEEDED = [...COLLECTIONS, 'profile'];
const TOUCH = {
  ...Object.fromEntries(COLLECTIONS.map((col) => [col, new RegExp(`^/api/v[13]/${col}(?:[./?]|$)`)])),
  profile: /^\/api\/v1\/profiles?(?:[./?]|$)/,
};
// Deletes every document of one collection; explicit date bounds skip the 4-day default window (v1-query-060).
// Entries use the filtered DELETE without a spec: upstream it runs the same delete as `/entries/*` (no type forced).
const RESET = {
  entries: '/api/v1/entries?find[date][$gte]=0',
  treatments: '/api/v1/treatments/*?find[created_at][$gte]=1970',
  devicestatus: '/api/v1/devicestatus/*?find[created_at][$gte]=1970',
};
// Nightscout has no filtered DELETE for activity, only DELETE /activity/:_id.
// The 1970 bound lists leftover rows outside the 4-day window (v1-query-060).
const ACTIVITY_LIST =
  '/api/v1/activity.json?find[created_at][$gte]=1970-01-01T00:00:00.000Z&count=100000';
// Nightscout has no filtered DELETE for profiles either; `/profile` has no date window, only a count.
// It hides soft-deleted profiles (isValid:false, v1-profile-008), so no case may seed one yet.
const PROFILE_LIST = '/api/v1/profile.json?count=1000';
const HEX_ID = /^[0-9a-f]{24}$/i;

/** True when this case seeds or calls `/api/v1/activity`. Realtime cases may omit `request`. */
export function touchesActivity(c) {
  return c.setup?.activity !== undefined || c.request?.path?.startsWith('/api/v1/activity') === true;
}

/**
 * The collections a case seeds or calls (`/api/v1/<collection>`, `/api/v3/<collection>`, any suffix; profile only
 * `/api/v1/profile` and `/api/v1/profiles`). Only these are reset, so a case needs no DELETE route of a collection it
 * never uses (a CORS probe resets nothing).
 * Caveat: a case that reads a collection through another path (`/api/v2/properties`, `/pebble`) without seeding it
 * is not reset and would see leftovers; seed that collection in its `setup`.
 */
export function touchedCollections(c, docs = setupDocs(c.setup)) {
  const path = c.request?.path ?? '';
  return SEEDED.filter((col) => docs[col].length > 0 || TOUCH[col].test(path));
}

/** The documents a case's `setup` inserts, per collection. */
export function setupDocs(setup = {}) {
  const generated = setup.generated ? generate(setup.generated) : {};
  const wanted = setup.generated?.collections ?? COLLECTIONS;
  return {
    ...Object.fromEntries(COLLECTIONS.map((c) => [
      c, [...(wanted.includes(c) ? generated[c] ?? [] : []), ...(setup[c] ?? [])],
    ])),
    profile: setup.profile ?? [],
    activity: setup.activity ?? [],
  };
}

async function parseBody(res) {
  const text = await res.text();
  if (/json/.test(res.headers.get('content-type') ?? '')) {
    try { return JSON.parse(text); } catch { /* keep the text */ }
  }
  return text;
}

/**
 * Each case first deletes the data of the collections it uses, so only throwaway servers are allowed: loopback or a
 * Docker service name (no dot, not an IP literal). A real Nightscout site has a dotted name or an IP address.
 */
export function assertThrowawayTarget(baseUrl) {
  const { hostname } = new URL(baseUrl);
  if (!['localhost', '127.0.0.1', '[::1]'].includes(hostname) && /[.:]/.test(hostname)) {
    throw new Error(`refusing to run against ${hostname}: cases delete all data; use a local or Docker target`);
  }
}

export function createClient(baseUrl, secret) {
  assertThrowawayTarget(baseUrl);
  const apiSecret = secret ? createHash('sha1').update(secret).digest('hex') : undefined;
  return async function request({ method, path, headers = {}, body, auth = true }) {
    const h = { ...headers };
    if (auth && apiSecret) h['api-secret'] = apiSecret;
    if (body !== undefined) h['content-type'] ??= 'application/json';
    const res = await fetch(new URL(path, baseUrl), {
      method, headers: h, body: body === undefined ? undefined : JSON.stringify(body),
    });
    return { status: res.status, headers: res.headers, body: await parseBody(res) };
  };
}

/** Empties a collection that has no filtered DELETE: list it, DELETE /api/v1/<name>/<_id> each, list again. */
async function resetListed(request, name, list) {
  const listed = await request({ method: 'GET', path: list });
  if (listed.status !== 200) throw new Error(`reset ${list} answered ${listed.status}`);
  if (!Array.isArray(listed.body)) throw new Error(`reset ${list} answered ${listed.status}`);
  for (const doc of listed.body) {
    const id = doc?._id;
    if (typeof id !== 'string' || !HEX_ID.test(id)) {
      throw new Error(`reset ${list} returned a non-24-hex _id`);
    }
    const path = `/api/v1/${name}/${id}`;
    const deleted = await request({ method: 'DELETE', path });
    if (deleted.status !== 200) throw new Error(`reset ${path} answered ${deleted.status}`);
  }
  const verify = await request({ method: 'GET', path: list });
  if (verify.status !== 200) throw new Error(`reset ${list} answered ${verify.status}`);
  if (!Array.isArray(verify.body)) throw new Error(`reset ${list} answered ${verify.status}`);
  if (verify.body.length !== 0) throw new Error(`reset ${name} left ${verify.body.length} documents`);
}

export async function prepare(request, c) {
  const docs = setupDocs(c.setup);
  for (const collection of touchedCollections(c, docs)) {
    if (collection === 'profile') {
      await resetListed(request, 'profile', PROFILE_LIST);
      continue;
    }
    const path = RESET[collection];
    const r = await request({ method: 'DELETE', path });
    if (r.status !== 200) throw new Error(`reset ${path} answered ${r.status}`);
  }
  for (const collection of SEEDED) {
    if (!docs[collection].length) continue;
    const r = await request({ method: 'POST', path: `/api/v1/${collection}`, body: docs[collection] });
    if (r.status !== 200) throw new Error(`setup ${collection} answered ${r.status}`);
  }
  const knownIds = new Set(COLLECTIONS.flatMap((col) => docs[col].map((d) => String(d._id).toLowerCase())));
  for (const d of docs.profile) {
    if (d._id != null) knownIds.add(String(d._id).toLowerCase());
  }
  if (touchesActivity(c)) {
    await resetListed(request, 'activity', ACTIVITY_LIST);
    if (docs.activity.length) {
      const r = await request({ method: 'POST', path: '/api/v1/activity', body: docs.activity });
      if (r.status !== 200) throw new Error(`setup /api/v1/activity answered ${r.status}`);
    }
    for (const d of docs.activity) {
      if (d._id != null) knownIds.add(String(d._id).toLowerCase());
    }
  }
  return knownIds;
}

function result(c, knownIds, res, realtime = {}, secrets = []) {
  const headers = res ? Object.fromEntries((c.compareHeaders ?? ['content-type']).map((h) => [h, res.headers.get(h)])) : {};
  const response = normalise({ status: res?.status ?? null, headers, body: res?.body ?? null, ...realtime },
    { knownIds, ignoreKeys: c.normalise?.ignoreKeys });
  assertRecordable(response, secrets);
  const problems = [];
  if (res && res.status !== c.expect.status) problems.push(`expected status ${c.expect.status}, got ${res.status}`);
  if (response.events) {
    const expected = c.expect?.events ?? [];
    if (response.events.length !== expected.length) {
      problems.push(`expected ${expected.length} events, got ${response.events.length}`);
    }
    expected.forEach(({ name }, i) => {
      if (response.events[i]?.name !== name) problems.push(`expected event ${name} at index ${i}`);
    });
  }
  return { response, problems };
}

export async function runCase(request, c) {
  const knownIds = await prepare(request, c);
  if (!c.auth) return result(c, knownIds, await request(c.request));
  try {
    const credentials = await bootstrapAuth(request, c.auth);
    const { request: act } = withCredentials(c, credentials);
    let res;
    try {
      res = await request(act);
    } catch {
      // The library message can hold the URL, and with it a `?token=` value.
      throw new Error('auth: the case request failed');
    }
    return result(c, knownIds, res, {}, Object.values(credentials));
  } finally {
    // Also after a failed bootstrap, which may have created the subject before failing.
    await removeSubject(request, c.auth.subject).catch(() => {});
  }
}

export async function runRealtimeCase(request, c, baseUrl) {
  assertThrowawayTarget(baseUrl);
  const knownIds = await prepare(request, c);
  const credentials = c.auth ? await bootstrapAuth(request, c.auth) : null;
  try {
    const { socket: options, request: act } = credentials ? withCredentials(c, credentials) : c;
    const collector = collectEvents(c.expect?.events ?? []);
    const { socket, ack } = await connectNamespace(baseUrl, options, c.id, collector);
    try {
      const res = act ? await request(act) : null;
      const events = await collector.wait(socket, c.socket.timeoutMs ?? 5000, c.id);
      return result(c, knownIds, res, { ack, events }, credentials ? Object.values(credentials) : []);
    } finally {
      socket.offAny(collector.receive);
      socket.disconnect();
    }
  } finally {
    // Leave no subject behind; the next case removes a leftover before creating its own anyway.
    if (credentials) await removeSubject(request, c.auth.subject).catch(() => {});
  }
}
