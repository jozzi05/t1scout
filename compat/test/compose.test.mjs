import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

// Read as text: two settings don't justify a YAML parser. Losing either one silently turns every v1 case
// against t1scout back into `pend`.
const compose = readFileSync(join(dirname(fileURLToPath(import.meta.url)), '..', 'compose.yaml'), 'utf8');

/** Lines of the top-level `<name>:` service block. */
function serviceBlock(name) {
  const lines = compose.split('\n');
  const start = lines.indexOf(`  ${name}:`);
  assert.notEqual(start, -1, `compose.yaml has no ${name} service`);
  const end = lines.findIndex((line, i) => i > start && /^ {0,2}\S/.test(line));
  return lines.slice(start + 1, end === -1 ? undefined : end);
}

test('the placeholder API secret is long enough for t1scout (at least 32 characters)', () => {
  const match = compose.match(/^ *&api-secret (\S+)$/m);
  assert.ok(match, 'compose.yaml defines the &api-secret placeholder');
  assert.ok(match[1].length >= 32, `${match[1]} has ${match[1].length} characters`);
});

test('the t1scout service sets the API secret and the legacy flags', () => {
  const block = serviceBlock('t1scout').map((line) => line.trim());
  assert.ok(block.includes('API_SECRET: *api-secret'), block.join('\n'));
  assert.ok(block.some((line) => /^T1SCOUT_LEGACY_FLAGS: \S+$/.test(line)), block.join('\n'));
});
