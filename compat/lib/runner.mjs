// Executes cases against a live server over HTTP.
import { createHash } from 'node:crypto';
import { generate } from './generate.mjs';
import { normalise } from './compare.mjs';

const COLLECTIONS = ['entries', 'treatments', 'devicestatus'];
// Delete everything the cases can create; explicit date bounds skip the 4-day default window (v1-query-060).
const RESET = [
  '/api/v1/entries/*?find[date][$gte]=0',
  '/api/v1/treatments/*?find[created_at][$gte]=1970',
  '/api/v1/devicestatus/*?find[created_at][$gte]=1970',
];

/** The documents a case's `setup` inserts, per collection. */
export function setupDocs(setup = {}) {
  const generated = setup.generated ? generate(setup.generated) : {};
  const wanted = setup.generated?.collections ?? COLLECTIONS;
  return Object.fromEntries(COLLECTIONS.map((c) => [
    c, [...(wanted.includes(c) ? generated[c] ?? [] : []), ...(setup[c] ?? [])],
  ]));
}

async function parseBody(res) {
  const text = await res.text();
  if (/json/.test(res.headers.get('content-type') ?? '')) {
    try { return JSON.parse(text); } catch { /* keep the text */ }
  }
  return text;
}

/**
 * Each case first deletes all data on the target, so only throwaway servers are allowed: loopback or a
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

/**
 * Reset the target, insert the case's setup data, run its request.
 * @returns {{response: object, problems: string[]}} normalised response and expectation failures
 */
export async function runCase(request, c) {
  for (const path of RESET) {
    const r = await request({ method: 'DELETE', path });
    if (r.status !== 200) throw new Error(`reset ${path} answered ${r.status}`);
  }
  const docs = setupDocs(c.setup);
  for (const collection of COLLECTIONS) {
    if (!docs[collection].length) continue;
    const r = await request({ method: 'POST', path: `/api/v1/${collection}`, body: docs[collection] });
    if (r.status !== 200) throw new Error(`setup ${collection} answered ${r.status}`);
  }
  const res = await request(c.request);
  const headers = Object.fromEntries((c.compareHeaders ?? ['content-type']).map((h) => [h, res.headers.get(h)]));
  const knownIds = new Set(COLLECTIONS.flatMap((col) => docs[col].map((d) => String(d._id).toLowerCase())));
  const response = normalise({ status: res.status, headers, body: res.body },
    { knownIds, ignoreKeys: c.normalise?.ignoreKeys ?? [] });
  const problems = res.status === c.expect.status ? [] : [`expected status ${c.expect.status}, got ${res.status}`];
  return { response, problems };
}
