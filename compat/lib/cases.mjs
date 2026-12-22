// Loading and validating case files (format: compat/README.md).
import { readdirSync, readFileSync } from 'node:fs';
import { basename, isAbsolute, join } from 'node:path';

export const CASE_ID = /^(v\d-[a-z]+-\d{3})(-[a-z0-9-]+)?$/;
const METHODS = ['GET', 'POST', 'PUT', 'DELETE'];
const T1SCOUT_KEYS = ['pending', 'differs'];
const DIFFERS_KEYS = ['reason', 'decision'];

function validateT1scout(t, problems) {
  if (t === undefined) return;
  if (t === null || typeof t !== 'object' || Array.isArray(t)) {
    problems.push('t1scout must be an object');
    return;
  }
  for (const k of Object.keys(t)) {
    if (!T1SCOUT_KEYS.includes(k)) problems.push(`unknown t1scout key ${k}`);
  }
  if ('pending' in t && 'differs' in t) problems.push('t1scout.pending and t1scout.differs cannot both be set');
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

/** Returns a list of problems with a parsed case; empty when valid. */
export function validateCase(c, fileName) {
  const problems = [];
  if (!CASE_ID.test(c.id ?? '')) problems.push(`id ${JSON.stringify(c.id)} is not v<N>-<area>-<NNN>[-slug]`);
  if (fileName && basename(fileName, '.json') !== c.id) problems.push(`file name must be ${c.id}.json`);
  if (!c.title) problems.push('title is required');
  if (!c.request || !METHODS.includes(c.request.method)) problems.push(`request.method must be one of ${METHODS}`);
  if (!c.request?.path?.startsWith('/')) problems.push('request.path must start with /');
  if (!Number.isInteger(c.expect?.status)) problems.push('expect.status must be an integer');
  for (const k of Object.keys(c.setup ?? {})) {
    if (!['generated', 'entries', 'treatments', 'devicestatus'].includes(k)) problems.push(`unknown setup key ${k}`);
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
