// Loading and validating case files (format: compat/README.md).
import { readdirSync, readFileSync } from 'node:fs';
import { basename, join } from 'node:path';

export const CASE_ID = /^(v\d-[a-z]+-\d{3})(-[a-z0-9-]+)?$/;
const METHODS = ['GET', 'POST', 'PUT', 'DELETE'];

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
