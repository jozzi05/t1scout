// Loading and validating case files (format: compat/README.md).
import { readdirSync, readFileSync } from 'node:fs';
import { basename, isAbsolute, join } from 'node:path';

export const CASE_ID = /^((?:v\d-[a-z]+|auth-v\d|rt-(?:proto|legacy|delta|storage|alarm))-\d{3})(-[a-z0-9]+(?:-[a-z0-9]+)*)?$/;
const METHODS = ['GET', 'POST', 'PUT', 'DELETE', 'OPTIONS'];
const T1SCOUT_KEYS = ['pending', 'differs'];
const DIFFERS_KEYS = ['reason', 'decision'];
const SETUP_KEYS = ['generated', 'entries', 'treatments', 'devicestatus', 'activity', 'profile'];
// generate.mjs fills only these collections; activity and profile setup are always literal arrays.
const GENERATED_COLLECTIONS = ['entries', 'treatments', 'devicestatus'];

function validateT1scout(t, problems) {
  if (t === undefined) return;
  if (t === null || typeof t !== 'object' || Array.isArray(t)) {
    problems.push('t1scout must be an object');
    return;
  }
  for (const k of Object.keys(t)) {
    if (!T1SCOUT_KEYS.includes(k)) problems.push(`unknown t1scout key ${k}`);
  }
  if ('pending' in t && t.pending !== true) problems.push('t1scout.pending must be true');
  if ('differs' in t) {
    const d = t.differs;
    if (d === null || typeof d !== 'object' || Array.isArray(d)) {
      problems.push('t1scout.differs must be an object');
    } else {
      for (const k of Object.keys(d)) {
        if (!DIFFERS_KEYS.includes(k)) problems.push(`unknown t1scout.differs key ${k}`);
      }
      if (typeof d.reason !== 'string' || d.reason.trim() === '') {
        problems.push('t1scout.differs.reason must be a non-empty string');
      }
      if (typeof d.decision !== 'string' || d.decision.trim() === '') {
        problems.push('t1scout.differs.decision must be a non-empty string');
      } else if (
        isAbsolute(d.decision)
        || d.decision.split(/[/\\]/).includes('..')
        || !d.decision.startsWith('docs/')
      ) {
        problems.push('t1scout.differs.decision must be a repo-relative docs/ path');
      }
    }
  }
  if (!('pending' in t) && !('differs' in t)) problems.push('t1scout must set pending or differs');
}

const isObject = (v) => v !== null && typeof v === 'object' && !Array.isArray(v);
const named = (v) => typeof v === 'string' && v.trim() !== '';

// `auth` asks the runner for a throwaway v2 subject (compat/lib/auth.mjs); its token and JWT are runtime-only.
function validateAuth(auth, request, problems) {
  const usesJwt = Object.values(request?.headers ?? {}).includes('Bearer ${jwt}');
  if (auth === undefined) {
    if (usesJwt) problems.push('Bearer ${jwt} requires auth');
    return;
  }
  if (!isObject(auth) || Object.keys(auth).some((k) => !['subject', 'roles'].includes(k))) {
    problems.push('auth must be {subject, roles}');
    return;
  }
  if (typeof auth.subject !== 'string' || !/^[a-z][a-z0-9-]{0,30}$/.test(auth.subject)) {
    problems.push('auth.subject must be a lower-case name');
  }
  if (!Array.isArray(auth.roles) || !auth.roles.length || !auth.roles.every(named)) {
    problems.push('auth.roles must be a non-empty array of role names');
  }
}

// The bootstrapped access token, substituted at runtime (compat/lib/auth.mjs).
export const ACCESS_TOKEN_PLACEHOLDER = '${accessToken}';

/**
 * HTTP cases: `${accessToken}` needs `auth` and may only be the whole `api-secret` header value or the whole
 * `?token=` value. A case with `auth` sends no literal `api-secret` or `Authorization` (`Bearer ${jwt}` aside).
 */
function validateHttpAuth({ auth, request }, problems) {
  validateAuth(auth, request, problems);
  const headers = Object.entries(request?.headers ?? {});
  const path = typeof request?.path === 'string' ? request.path : '';
  const query = path.includes('?') ? path.slice(path.indexOf('?') + 1).split('&') : [];
  const allowed = query.filter((pair) => pair === `token=${ACCESS_TOKEN_PLACEHOLDER}`).length
    + headers.filter(([k, v]) => /^api-secret$/i.test(k) && v === ACCESS_TOKEN_PLACEHOLDER).length;
  const used = JSON.stringify(request ?? {}).split(ACCESS_TOKEN_PLACEHOLDER).length - 1;
  if (used && auth === undefined) problems.push('${accessToken} requires auth');
  if (used !== allowed) problems.push('${accessToken} must be the whole api-secret header or ?token= value');
  if (auth !== undefined && headers.some(([k, v]) =>
    (/^api-secret$/i.test(k) && v !== ACCESS_TOKEN_PLACEHOLDER)
    || (/^authorization$/i.test(k) && v !== 'Bearer ${jwt}'))) {
    problems.push('a case with auth takes its credential from the bootstrap');
  }
}

function validateSocket({ socket, expect, request, auth }, problems) {
  if (!isObject(socket)) {
    problems.push('socket must be an object');
    return;
  }
  const { namespace, timeoutMs, subscribe } = socket;
  if (!['/', '/storage', '/alarm'].includes(namespace)) {
    problems.push('socket.namespace must be /, /storage or /alarm');
  }
  if (timeoutMs !== undefined && (!Number.isInteger(timeoutMs) || timeoutMs < 1 || timeoutMs > 2_147_483_647)) {
    problems.push('socket.timeoutMs must be a positive 32-bit integer');
  }
  if (subscribe !== undefined && (!named(subscribe?.event) || !isObject(subscribe?.payload))) {
    problems.push('socket.subscribe requires an event and a payload object');
  }
  if (Object.keys(subscribe?.payload ?? {}).some((k) => /token$|^jwt$|secret$/i.test(k))
      || Object.entries(request?.headers ?? {}).some(([k, v]) =>
        /^api-secret$/i.test(k) || (/^authorization$/i.test(k) && v !== 'Bearer ${jwt}'))) {
    problems.push('realtime credentials must be supplied at runtime');
  }
  validateAuth(auth, request, problems);
  if (expect?.events !== undefined && (!Array.isArray(expect.events) || !expect.events.every((e) => named(e?.name)))) {
    problems.push('expect.events must be an array of named events');
  }
}

/** Returns a list of problems with a parsed case; empty when valid. */
export function validateCase(c, fileName) {
  const problems = [];
  const realtime = typeof c.id === 'string' && c.id.startsWith('rt-');
  if (!CASE_ID.test(c.id ?? '')) {
    problems.push(`id ${JSON.stringify(c.id)} is not ${realtime ? 'rt' : 'v<N>'}-<area>-<NNN>[-slug]`);
  }
  if (fileName && basename(fileName, '.json') !== c.id) problems.push(`file name must be ${c.id}.json`);
  if (!c.title) problems.push('title is required');
  if (realtime) validateSocket(c, problems);
  else if (c.socket !== undefined) problems.push('socket requires an rt case id');
  else validateHttpAuth(c, problems);
  if (!realtime || c.request !== undefined || c.expect?.status !== undefined) {
    if (!METHODS.includes(c.request?.method)) problems.push(`request.method must be one of ${METHODS}`);
    if (typeof c.request?.path !== 'string' || !c.request.path.startsWith('/')) problems.push('request.path must start with /');
    if (!Number.isInteger(c.expect?.status)) problems.push('expect.status must be an integer');
  }
  for (const k of Object.keys(c.setup ?? {})) {
    if (!SETUP_KEYS.includes(k)) problems.push(`unknown setup key ${k}`);
  }
  if (c.setup?.generated !== undefined) {
    const generated = c.setup.generated;
    if (!isObject(generated)) {
      problems.push('setup.generated must be an object');
    } else if (generated.collections !== undefined) {
      if (!Array.isArray(generated.collections)
          || !generated.collections.every((name) => GENERATED_COLLECTIONS.includes(name))) {
        problems.push('setup.generated.collections must list only entries, treatments, and devicestatus');
      }
    }
  }
  validateT1scout(c.t1scout, problems);
  return problems;
}

function* walk(dir) {
  for (const e of readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
    if (e.isDirectory()) yield* walk(join(dir, e.name));
    else if (e.name.endsWith('.json')) yield join(dir, e.name);
  }
}

/** Load all cases under `dir`, optionally only ids starting with `filter`. Throws on invalid cases. */
export function loadCases(dir, filter = '') {
  const cases = [];
  for (const file of walk(dir)) {
    const c = JSON.parse(readFileSync(file, 'utf8'));
    const problems = validateCase(c, file);
    if (problems.length) throw new Error(`${file}: ${problems.join('; ')}`);
    if (c.id.startsWith(filter)) cases.push(c);
  }
  const ids = cases.map((c) => c.id);
  const dup = ids.find((id, i) => ids.indexOf(id) !== i);
  if (dup) throw new Error(`duplicate case id ${dup}`);
  return cases;
}
