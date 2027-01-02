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

const TOKENS = { primary: '#112233', 'on-primary': '#ffffff' };

test('resolveSource removes comments and the whitespace after them', () => {
  assert.equal(
    resolveSource('<svg>\n  <!-- a\n b -->\n  <rect/></svg>', TOKENS),
    '<svg>\n  <rect/></svg>',
  );
});

test('resolveSource leaves no comment opener when comments overlap', () => {
  const resolved = resolveSource('<svg><!<!--- -->-- x --><rect/></svg>', TOKENS);
  assert.equal(resolved, '<svg><rect/></svg>');
  assert.ok(!resolved.includes('<!--'));
});

test('resolveSource rejects an unterminated comment', () => {
  assert.throws(
    () => resolveSource('<svg><!-- open <rect/></svg>', TOKENS),
    /unterminated comment/,
  );
});

test('resolveSource replaces placeholders with token values', () => {
  assert.equal(
    resolveSource('<rect fill="{{primary}}" stroke="{{on-primary}}"/>', TOKENS),
    '<rect fill="#112233" stroke="#ffffff"/>',
  );
});

test('resolveSource throws on an unknown placeholder', () => {
  assert.throws(
    () => resolveSource('<rect fill="{{nope}}"/>', TOKENS),
    /unknown placeholder \{\{nope\}\}/,
  );
});
