// Verifies the production build (`mise run build:web` / `mise run build`) contains only theme
// utilities and no arbitrary-value, arbitrary-property, variable-shorthand or bracket-variant
// classes. Runs with `node --test 'e2e/*.test.js'` via `mise run test:ui:embedded`.
import assert from 'node:assert/strict';
import { existsSync } from 'node:fs';
import { readdir, readFile } from 'node:fs/promises';
import { join, relative } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { findArbitraryClasses } from './css-arbitrary.js';

const DIST_DIR = fileURLToPath(new URL('../dist', import.meta.url));
const MAX_REPORTED_PER_FILE = 20;

async function listFiles(dir) {
  const entries = await readdir(dir, { withFileTypes: true });
  const files = [];
  for (const entry of entries) {
    const fullPath = join(dir, entry.name);
    if (entry.isDirectory()) {
      files.push(...(await listFiles(fullPath)));
    } else if (entry.isFile()) {
      files.push(fullPath);
    }
  }
  return files;
}

test('web/dist CSS contains only theme utilities (no arbitrary classes)', async () => {
  if (!existsSync(DIST_DIR)) {
    throw new Error(`web/dist not found at ${DIST_DIR}: run \`mise run build\` first`);
  }

  const files = await listFiles(DIST_DIR);
  if (files.length === 0) {
    throw new Error(`web/dist at ${DIST_DIR} is empty: run \`mise run build\` first`);
  }

  const cssFiles = files.filter((file) => file.endsWith('.css'));
  const failures = [];
  for (const file of cssFiles) {
    const content = await readFile(file, 'utf8');
    const offenders = findArbitraryClasses(content);
    if (offenders.length > 0) {
      const name = relative(DIST_DIR, file);
      const shown = offenders.slice(0, MAX_REPORTED_PER_FILE).join(', ');
      const suffix =
        offenders.length > MAX_REPORTED_PER_FILE
          ? ` (+${offenders.length - MAX_REPORTED_PER_FILE} more)`
          : '';
      failures.push(`${name}: ${shown}${suffix}`);
    }
  }

  assert.deepEqual(failures, []);
});
