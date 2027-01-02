// Verifies the production build (`mise run build:web` / `mise run build`) drops the dev-only catalog page
// and its test ids. Runs with `node --test 'e2e/*.test.js'` via `mise run test:ui:embedded`.
import assert from 'node:assert/strict';
import { existsSync } from 'node:fs';
import { readdir, readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const DIST_DIR = fileURLToPath(new URL('../dist', import.meta.url));
const FORBIDDEN_MARKERS = [
  'catalog-page',
  'catalog-entry-',
  'catalog-state-preview',
  'catalog-open-full-page-',
  '/dev/components',
  // The design prototypes (a test id on every prototype root) and the candidate themes of directions.css,
  // unquoted as minified CSS writes them and quoted as the source does.
  'prototype-screen',
  'data-theme=signal',
  'data-theme=warm',
  "data-theme='signal'",
  "data-theme='warm'",
  'data-theme="signal"',
  'data-theme="warm"',
];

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

test('web/dist excludes the dev-only catalog page', async () => {
  if (!existsSync(DIST_DIR)) {
    throw new Error(`web/dist not found at ${DIST_DIR}: run \`mise run build\` first`);
  }

  const files = await listFiles(DIST_DIR);
  if (files.length === 0) {
    throw new Error(`web/dist at ${DIST_DIR} is empty: run \`mise run build\` first`);
  }

  const matches = [];
  for (const file of files) {
    const content = await readFile(file, 'utf8');
    for (const marker of FORBIDDEN_MARKERS) {
      if (content.includes(marker)) {
        matches.push(`${file}: contains "${marker}"`);
      }
    }
  }

  assert.deepEqual(matches, []);
});
