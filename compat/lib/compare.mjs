// Normalising responses and diffing two of them. Pure functions, no I/O.

export const SERVER_TIME_KEYS = ['srvModified', 'srvCreated', 'lastModified'];
const HEX_ID = /^[0-9a-f]{24}$/i;

// Check both live and file sources before a response reaches the recorder or a value-bearing diff.
export function assertRecordable(response, secrets = []) {
  const text = JSON.stringify(response);
  if (/\b(?:authorization|(?:access|refresh|jwt)?[-_]?token|jwt|(?:api[-_]?)?secret|set-cookie)(?:\\?")?\s*[:=]/i.test(text)
      || /\bBearer\s+|\beyJ[\w-]*\.[\w-]+\.[\w-]*|\b\w{1,10}-[a-f0-9]{16}\b/i.test(text)
      || secrets.some((s) => s && text.includes(s))) {
    throw new Error('refusing to record or compare a response containing credentials');
  }
}

/**
 * Make a recorded response comparable across servers and runs:
 * - `_id` values the case did not send become `<id:N>`, numbered by first appearance;
 * - server timestamps become `<server-time>`;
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
  const result = { ...response, body: walk(response.body) };
  if ('ack' in response) result.ack = walk(response.ack);
  if ('events' in response) {
    result.events = response.events.map(({ name, payload }) => ({ name, payload: walk(payload) }));
  }
  return result;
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
  for (const key of ['status', 'headers', 'body', 'ack', 'events']) {
    diffValues(left[key], right[key], key, out);
  }
  return out;
}

function appendDiffs(lines, differences, maxPerCase) {
  for (const d of differences.slice(0, maxPerCase)) lines.push(`        ${d}`);
  if (differences.length > maxPerCase) lines.push(`        … ${differences.length - maxPerCase} more`);
}

function failedResult(r) {
  if (r.outcome) return r.outcome === 'fail' || r.outcome === 'stale';
  return Boolean(r.error || r.differences.length);
}

/** Render a comparison of many cases. `results`: [{id, differences: string[], error?: string, outcome?: string}]. */
export function report(results, leftName, rightName, maxPerCase = 20) {
  const lines = [`Comparing ${leftName} (left) with ${rightName} (right)`];
  for (const { id, differences, error, outcome } of results) {
    if (outcome === 'pending') {
      lines.push(`pend  ${id}`);
      if (error) lines.push(`        ${error}`);
      else appendDiffs(lines, differences, maxPerCase);
      continue;
    }
    if (outcome === 'intended') {
      lines.push(`xdiff ${id}`);
      appendDiffs(lines, differences, maxPerCase);
      continue;
    }
    if (outcome === 'stale') { lines.push(`STALE ${id}`); continue; }
    if (error) { lines.push(`ERROR ${id}: ${error}`); continue; }
    if (differences.length === 0) { lines.push(`ok    ${id}`); continue; }
    lines.push(`DIFF  ${id}`);
    appendDiffs(lines, differences, maxPerCase);
  }
  const failed = results.filter(failedResult).length;
  if (results.some((r) => r.outcome)) {
    const passed = results.filter((r) => r.outcome === 'pass').length;
    const pending = results.filter((r) => r.outcome === 'pending').length;
    const intended = results.filter((r) => r.outcome === 'intended').length;
    lines.push(`${passed} passed, ${pending} pending, ${intended} intended, ${failed} failed, ${results.length} cases`);
  } else {
    lines.push(`${results.length - failed} passed, ${failed} failed, ${results.length} cases`);
  }
  return lines.join('\n');
}
