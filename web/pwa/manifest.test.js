// The web app manifest and head tags from pwa/plugin.ts, checked against the theme (src/styles.css), the
// translations and the generated icons. Runs with `node --test 'pwa/*.test.js'` via `mise run test:web`.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

import { oklchToHex, tokenHex } from './oklch.js';
import { APPLE_TOUCH_ICON, FAVICON, headTags, MANIFEST_FILE, webManifest } from './plugin.ts';

const css = readFileSync(new URL('../src/styles.css', import.meta.url), 'utf8');
const readJson = (path) => JSON.parse(readFileSync(new URL(path, import.meta.url), 'utf8'));
const en = readJson('../src/i18n/locales/en.json');
const pl = readJson('../src/i18n/locales/pl.json');
const manifest = webManifest(css);
const publicFile = (src) => new URL(`../public${src}`, import.meta.url);

/** Width and height from a PNG's IHDR chunk; fails if the file is not a PNG. */
function pngSize(bytes) {
  const signature = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  assert.deepEqual(bytes.subarray(0, 8), signature, 'PNG signature');
  assert.equal(bytes.toString('latin1', 12, 16), 'IHDR', 'first chunk is IHDR');
  return `${bytes.readUInt32BE(16)}x${bytes.readUInt32BE(20)}`;
}

test('oklchToHex() converts known colours', () => {
  assert.equal(oklchToHex([1, 0, 0]), '#ffffff');
  assert.equal(oklchToHex([0, 0, 0]), '#000000');
  assert.equal(oklchToHex([0.62796, 0.25768, 29.2339]), '#ff0000');
});

test('the app is installed at the root, standalone', () => {
  assert.equal(manifest.id, '/');
  assert.equal(manifest.start_url, '/');
  assert.equal(manifest.scope, '/');
  assert.equal(manifest.display, 'standalone');
});

test('name and short name are the app name, the same in every language', () => {
  assert.equal(en.app.name, pl.app.name);
  assert.equal(manifest.name, en.app.name);
  assert.equal(manifest.short_name, en.app.name);
});

test('background and theme colour are the light surface colour', () => {
  const surface = tokenHex(css, 'surface', 'light');
  assert.match(surface, /^#[0-9a-f]{6}$/);
  assert.equal(manifest.background_color, surface);
  assert.equal(manifest.theme_color, surface);
});

test('the manifest has no text that would need translating', () => {
  assert.equal('description' in manifest, false);
  assert.equal('lang' in manifest, false);
});

test('icons: 192 and 512 px PNGs for both the any and maskable purposes', () => {
  const declared = manifest.icons.map(({ sizes, type, purpose }) => `${purpose} ${sizes} ${type}`);
  assert.deepEqual(declared.sort(), [
    'any 192x192 image/png',
    'any 512x512 image/png',
    'maskable 192x192 image/png',
    'maskable 512x512 image/png',
  ]);
});

test('every manifest icon exists and its PNG size matches the declared size', () => {
  const actual = manifest.icons.map(({ src }) => pngSize(readFileSync(publicFile(src))));
  assert.deepEqual(
    actual,
    manifest.icons.map(({ sizes }) => sizes),
  );
});

test('the apple touch icon is a 180 px PNG and the favicon an SVG', () => {
  assert.equal(pngSize(readFileSync(publicFile(APPLE_TOUCH_ICON))), '180x180');
  assert.match(readFileSync(publicFile(FAVICON), 'utf8'), /^<svg[\s>]/);
});

test('icons are root files, never under assets/ (cached as immutable)', () => {
  const srcs = [...manifest.icons.map(({ src }) => src), APPLE_TOUCH_ICON, FAVICON];
  assert.deepEqual(
    srcs.filter((src) => !src.startsWith('/icons/')),
    [],
  );
});

test('head tags link the manifest and icons and set theme-color per colour scheme', () => {
  const tags = headTags(css).map(({ tag, attrs }) => ({ tag, ...attrs }));
  assert.deepEqual(tags, [
    { tag: 'link', rel: 'manifest', href: `/${MANIFEST_FILE}` },
    { tag: 'link', rel: 'icon', href: FAVICON, type: 'image/svg+xml' },
    { tag: 'link', rel: 'apple-touch-icon', href: APPLE_TOUCH_ICON },
    {
      tag: 'meta',
      name: 'theme-color',
      media: '(prefers-color-scheme: light)',
      content: tokenHex(css, 'surface', 'light'),
    },
    {
      tag: 'meta',
      name: 'theme-color',
      media: '(prefers-color-scheme: dark)',
      content: tokenHex(css, 'surface', 'dark'),
    },
  ]);
});

test('the manifest is emitted as dist/manifest.webmanifest', () => {
  assert.equal(MANIFEST_FILE, 'manifest.webmanifest');
});
