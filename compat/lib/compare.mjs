// Normalising responses and diffing two of them. Pure functions, no I/O.

export const SERVER_TIME_KEYS = ['srvModified', 'srvCreated'];
const HEX_ID = /^[0-9a-f]{24}$/i;

/**
 * Make a recorded response comparable across servers and runs:
 * - `_id` values the case did not send become `<id:N>`, numbered by first appearance;
 * - server timestamps (`srvModified`, `srvCreated`) become `<server-time>`;
 * - keys listed in `ignoreKeys` become `<ignored>` wherever they appear.
 * @param {{status:number, headers:object, body:any}} response
 * @param {{knownIds?: Set<string>, ignoreKeys?: string[]}} opts
 */
export function normalise(response, { knownIds = new Set(), ignoreKeys = [] } = {}) {
  const ids = new Map();
  const walk = (value, key) => {
    if (ignoreKeys.includes(key)) return '<ignored>';
    if (SERVER_TIME_KEYS.includes(key) && value != null) return '<server-time>';
    if (key === '_id' && typeof value === 'string' && HEX_ID.test(value) && !knownIds.has(value.toLowerCase())) {
      if (!ids.has(value)) ids.set(value, `<id:${ids.size + 1}>`);
      return ids.get(value);
    }
    if (Array.isArray(value)) return value.map((v) => walk(v));
    if (value && typeof value === 'object') {
      return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, walk(v, k)]));
    }
    return value;
  };
  return { ...response, body: walk(response.body) };
}

const show = (v) => (v === undefined ? '(missing)' : JSON.stringify(v));

function diffValues(a, b, path, out) {
  if (Array.isArray(a) && Array.isArray(b)) {
    if (a.length !== b.length) out.push(`${path}: length ${a.length} ≠ ${b.length}`);
    for (let i = 0; i < Math.min(a.length, b.length); i++) diffValues(a[i], b[i], `${path}[${i}]`, out);
    return out;
  }
  const isObj = (v) => v && typeof v === 'object' && !Array.isArray(v);
  if (isObj(a) && isObj(b)) {
    for (const k of new Set([...Object.keys(a), ...Object.keys(b)])) diffValues(a[k], b[k], `${path}.${k}`, out);
    return out;
  }
  if (typeof a === 'string' && typeof b === 'string' && (a.includes('\n') || b.includes('\n'))) {
    const al = a.split(/\r?\n/), bl = b.split(/\r?\n/);
    if (al.length !== bl.length) out.push(`${path}: ${al.length} lines ≠ ${bl.length} lines`);
    for (let i = 0; i < Math.max(al.length, bl.length); i++) {
      if (al[i] !== bl[i]) out.push(`${path} line ${i + 1}: ${show(al[i])} ≠ ${show(bl[i])}`);
    }
    return out;
  }
  if (JSON.stringify(a) !== JSON.stringify(b)) out.push(`${path}: ${show(a)} ≠ ${show(b)}`);
  return out;
}

/** List of human-readable differences (`path: left ≠ right`); empty when equal. */
export function diff(left, right) {
  const out = [];
  diffValues(left.status, right.status, 'status', out);
  diffValues(left.headers, right.headers, 'headers', out);
  diffValues(left.body, right.body, 'body', out);
  return out;
}

/** Render a comparison of many cases. `results`: [{id, differences: string[], error?: string}]. */
export function report(results, leftName, rightName, maxPerCase = 20) {
  const lines = [`Comparing ${leftName} (left) with ${rightName} (right)`];
  for (const { id, differences, error } of results) {
    if (error) { lines.push(`ERROR ${id}: ${error}`); continue; }
    if (differences.length === 0) { lines.push(`ok    ${id}`); continue; }
    lines.push(`DIFF  ${id}`);
    for (const d of differences.slice(0, maxPerCase)) lines.push(`        ${d}`);
    if (differences.length > maxPerCase) lines.push(`        … ${differences.length - maxPerCase} more`);
  }
  const failed = results.filter((r) => r.error || r.differences.length).length;
  lines.push(`${results.length - failed} passed, ${failed} failed, ${results.length} cases`);
  return lines.join('\n');
}
