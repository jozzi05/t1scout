// Generates the app icons in web/public/icons/ from the SVG sources in web/pwa/ (`mise run icons:web`).
// `{{primary}}` and `{{on-primary}}` in the sources become the light theme's token values (src/styles.css).
// PNGs are rasterised with Playwright's Chromium and committed, so builds and Docker need no browser.
// It also writes icons.inputs.sha256, which icons.test.js recomputes to catch stale icons.
import { createHash } from 'node:crypto';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';

import { tokenHex } from './oklch.js';

const PWA_DIR = new URL('./', import.meta.url);
const OUT_DIR = new URL('../public/icons/', import.meta.url);
const STYLES = new URL('../src/styles.css', import.meta.url);
export const INPUTS_HASH_FILE = new URL('icons.inputs.sha256', PWA_DIR);

/** Theme tokens the sources use, as `{{name}}` placeholders. */
const TOKENS = ['primary', 'on-primary'];

/** `[output file, source file, size in px]`; the favicon is the resolved `any` source itself. */
export const PNG_OUTPUTS = [
  ['icon-192.png', 'icon.svg', 192],
  ['icon-512.png', 'icon.svg', 512],
  ['icon-maskable-192.png', 'icon-maskable.svg', 192],
  ['icon-maskable-512.png', 'icon-maskable.svg', 512],
  // iOS fills transparency with black, so the touch icon uses the full-bleed artwork.
  ['apple-touch-icon-180.png', 'icon-maskable.svg', 180],
];
export const FAVICON_OUTPUT = ['favicon.svg', 'icon.svg'];

const SOURCES = ['icon.svg', 'icon-maskable.svg'];

/** Sources and the resolved token values: everything the icons are generated from. */
export async function iconInputs() {
  const css = await readFile(STYLES, 'utf8');
  const tokens = Object.fromEntries(TOKENS.map((name) => [name, tokenHex(css, name, 'light')]));
  const sources = Object.fromEntries(
    await Promise.all(
      SOURCES.map(async (name) => [name, await readFile(new URL(name, PWA_DIR), 'utf8')]),
    ),
  );
  return { tokens, sources };
}

/** sha256 over the sources, the token values and the output list, as lowercase hex. */
export function inputsHash({ tokens, sources }) {
  const hash = createHash('sha256');
  for (const name of SOURCES) hash.update(`${name}\n${sources[name]}\n`);
  for (const name of TOKENS) hash.update(`${name}=${tokens[name]}\n`);
  hash.update(JSON.stringify([PNG_OUTPUTS, FAVICON_OUTPUT]));
  return hash.digest('hex');
}

/** `source` without its `<!-- … -->` comments; throws if an unterminated `<!--` is left. */
function stripComments(source) {
  // Removing one comment can join the text around it into a new one, so repeat until nothing changes.
  let stripped = source;
  let previous;
  do {
    previous = stripped;
    stripped = stripped.replace(/<!--[\s\S]*?-->\s*/g, '');
  } while (stripped !== previous);
  if (stripped.includes('<!--')) throw new Error('unterminated comment <!-- in icon source');
  return stripped;
}

/** A source with its placeholders replaced and its comments removed. */
export function resolveSource(source, tokens) {
  return stripComments(source).replace(/\{\{([a-z-]+)\}\}/g, (match, name) => {
    if (!(name in tokens)) throw new Error(`unknown placeholder ${match}`);
    return tokens[name];
  });
}

async function generate() {
  const inputs = await iconInputs();
  const resolved = Object.fromEntries(
    SOURCES.map((name) => [name, resolveSource(inputs.sources[name], inputs.tokens)]),
  );
  await mkdir(OUT_DIR, { recursive: true });

  const { chromium } = await import('playwright');
  const browser = await chromium.launch();
  try {
    const page = await browser.newPage({ deviceScaleFactor: 1 });
    for (const [file, source, size] of PNG_OUTPUTS) {
      const svg = resolved[source].replace('<svg ', `<svg width="${size}" height="${size}" `);
      await page.setViewportSize({ width: size, height: size });
      await page.setContent(`<!doctype html><body style="margin:0">${svg}</body>`);
      await page.screenshot({
        path: fileURLToPath(new URL(file, OUT_DIR)),
        clip: { x: 0, y: 0, width: size, height: size },
        omitBackground: true,
      });
    }
  } finally {
    await browser.close();
  }

  const [faviconFile, faviconSource] = FAVICON_OUTPUT;
  await writeFile(new URL(faviconFile, OUT_DIR), resolved[faviconSource]);
  await writeFile(INPUTS_HASH_FILE, `${inputsHash(inputs)}\n`);
}

if (import.meta.main) {
  await generate();
}
