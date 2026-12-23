// The committed icons (web/public/icons/) are generated from the current sources and theme tokens.
// Runs with `node --test 'pwa/*.test.js'` via `mise run test:web`.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

import {
  FAVICON_OUTPUT,
  iconInputs,
  INPUTS_HASH_FILE,
  inputsHash,
  PNG_OUTPUTS,
  resolveSource,
} from './icons.js';

test('icons.inputs.sha256 matches the sources and the theme', async () => {
  const recorded = readFileSync(INPUTS_HASH_FILE, 'utf8').trim();
  assert.equal(
    inputsHash(await iconInputs()),
    recorded,
    'icons are stale: run `mise run icons:web` and commit the result',
  );
});

test('the inputs hash changes when a token value changes', async () => {
  const inputs = await iconInputs();
  const changed = { ...inputs, tokens: { ...inputs.tokens, primary: '#000000' } };
  assert.notEqual(inputsHash(changed), inputsHash(inputs));
});

test('the committed favicon is the resolved any-purpose source', async () => {
  const inputs = await iconInputs();
  const [file, source] = FAVICON_OUTPUT;
  const favicon = readFileSync(new URL(`../public/icons/${file}`, import.meta.url), 'utf8');
  assert.equal(favicon, resolveSource(inputs.sources[source], inputs.tokens));
});

test('every source placeholder is a known token', async () => {
  const inputs = await iconInputs();
  const resolved = Object.values(inputs.sources).map((s) => resolveSource(s, inputs.tokens));
  assert.deepEqual(
    resolved.filter((s) => s.includes('{{')),
    [],
  );
  assert.throws(() => resolveSource('{{nope}}', inputs.tokens), /unknown placeholder/);
});

test('every generated PNG exists', () => {
  const missing = PNG_OUTPUTS.map(([file]) => file).filter((file) => {
    try {
      readFileSync(new URL(`../public/icons/${file}`, import.meta.url));
      return false;
    } catch {
      return true;
    }
  });
  assert.deepEqual(missing, []);
});
