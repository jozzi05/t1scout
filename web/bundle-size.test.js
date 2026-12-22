// Tests for `bundle-size.js` using isolated `fs.mkdtemp` fixtures. Runs with `node --test`.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { test } from 'node:test';
import { gzipSync } from 'node:zlib';

import { analyzeBundle, reportBundleSize } from './bundle-size.js';

const SCRIPT_PATH = path.resolve(import.meta.dirname, 'bundle-size.js');

function makeTempDir(t) {
  const dir = mkdtempSync(path.join(tmpdir(), 't1scout-bundle-size-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
}

function writeFixture(root, relativePath, content) {
  const fullPath = path.join(root, relativePath);
  mkdirSync(path.dirname(fullPath), { recursive: true });
  writeFileSync(fullPath, content);
  const buf = Buffer.isBuffer(content) ? content : Buffer.from(content, 'utf8');
  return { raw: buf.length, gzip: gzipSync(buf, { level: 9 }).length };
}

test('classifies entry script, modulepreload and stylesheet as initial, other assets/*.js as lazy, with deterministic sorted totals', (t) => {
  const dir = makeTempDir(t);
  writeFixture(
    dir,
    'index.html',
    `<!doctype html>
<html>
  <head>
    <script src="/color-scheme.js"></script>
    <link rel="stylesheet" href="/pressable.css" />
    <script type="module" crossorigin src="/assets/z-entry.js"></script>
    <link rel="modulepreload" crossorigin href="/assets/a-preload.js">
    <link rel="stylesheet" crossorigin href="/assets/m-styles.css">
  </head>
</html>`,
  );

  const entrySize = writeFixture(dir, 'assets/z-entry.js', 'console.log("entry");'.repeat(20));
  const preloadSize = writeFixture(dir, 'assets/a-preload.js', 'export const x = 1;'.repeat(15));
  const cssSize = writeFixture(
    dir,
    'assets/m-styles.css',
    'body{margin:0;color:black;}'.repeat(10),
  );
  const lazyBSize = writeFixture(dir, 'assets/lazy-b.js', 'export const b = "route-b";'.repeat(12));
  const lazyASize = writeFixture(dir, 'assets/lazy-a.js', 'export const a = "route-a";'.repeat(8));

  const first = analyzeBundle(dir);
  const second = analyzeBundle(dir);

  assert.deepEqual(
    first.initial.map((a) => a.name),
    ['assets/a-preload.js', 'assets/m-styles.css', 'assets/z-entry.js'],
  );
  assert.deepEqual(
    first.lazy.map((a) => a.name),
    ['assets/lazy-a.js', 'assets/lazy-b.js'],
  );

  for (const item of [...first.initial, ...first.lazy]) {
    assert.ok(Number.isInteger(item.raw), `${item.name} raw is an integer`);
    assert.ok(Number.isInteger(item.gzip), `${item.name} gzip is an integer`);
  }

  assert.deepEqual(first.totals.initial, {
    raw: preloadSize.raw + cssSize.raw + entrySize.raw,
    gzip: preloadSize.gzip + cssSize.gzip + entrySize.gzip,
  });
  assert.deepEqual(first.totals.lazy, {
    raw: lazyASize.raw + lazyBSize.raw,
    gzip: lazyASize.gzip + lazyBSize.gzip,
  });
  assert.equal(first.markdown, second.markdown);

  const preloadIdx = first.markdown.indexOf('`assets/a-preload.js`');
  const cssIdx = first.markdown.indexOf('`assets/m-styles.css`');
  const entryIdx = first.markdown.indexOf('`assets/z-entry.js`');
  assert.ok(preloadIdx > 0 && preloadIdx < cssIdx && cssIdx < entryIdx);
  assert.match(first.markdown, new RegExp(`${first.totals.initial.raw} B`));
  assert.match(first.markdown, new RegExp(`${first.totals.lazy.raw} B`));
});

test('reports fonts referenced from initial CSS on their own line, excluded from initial JS + CSS total', (t) => {
  const dir = makeTempDir(t);
  writeFixture(
    dir,
    'index.html',
    `<!doctype html>
<html>
  <head>
    <script type="module" src="/assets/index.js"></script>
    <link rel="stylesheet" href="/assets/index.css">
  </head>
</html>`,
  );

  const jsSize = writeFixture(dir, 'assets/index.js', 'export const app = true;'.repeat(10));
  const cssSize = writeFixture(
    dir,
    'assets/index.css',
    `@font-face{font-family:Inter;src:url(/assets/inter-latin-wght-normal.woff2) format("woff2")}` +
      `@font-face{font-family:Inter;src:url('/assets/inter-latin-ext-wght-normal.woff2') format("woff2")}`,
  );
  const latinFont = writeFixture(
    dir,
    'assets/inter-latin-wght-normal.woff2',
    Buffer.alloc(1024, 1),
  );
  const latinExtFont = writeFixture(
    dir,
    'assets/inter-latin-ext-wght-normal.woff2',
    Buffer.alloc(2048, 2),
  );

  const report = analyzeBundle(dir);

  assert.deepEqual(
    report.fonts.map((f) => f.name),
    ['assets/inter-latin-ext-wght-normal.woff2', 'assets/inter-latin-wght-normal.woff2'],
  );
  assert.deepEqual(report.totals.initial, {
    raw: jsSize.raw + cssSize.raw,
    gzip: jsSize.gzip + cssSize.gzip,
  });
  assert.deepEqual(report.totals.fonts, {
    raw: latinFont.raw + latinExtFont.raw,
    gzip: latinFont.gzip + latinExtFont.gzip,
  });

  const fontLine = report.markdown
    .split('\n')
    .find((line) => line.startsWith('Fonts referenced by initial CSS'));
  assert.ok(fontLine, 'dedicated font summary line is present');
  assert.match(fontLine, /2 `\.woff2` files/);
  assert.match(fontLine, /excluded from initial JS \+ CSS total/);
  assert.match(fontLine, new RegExp(`${report.totals.fonts.raw} B`));
  assert.match(fontLine, /gzip n\/a/);
});

test('appends Markdown table to GITHUB_STEP_SUMMARY when set, and prints to stdout when unset', (t) => {
  const dir = makeTempDir(t);
  writeFixture(
    dir,
    'index.html',
    `<!doctype html>
<html><head><script type="module" src="/assets/index.js"></script></head></html>`,
  );
  writeFixture(dir, 'assets/index.js', 'console.log("hi");');

  const summaryPath = path.join(dir, 'step-summary.md');
  writeFileSync(summaryPath, '# Existing summary\n', 'utf8');

  let writtenWhenSet = '';
  const withSummary = reportBundleSize(dir, {
    summaryPath,
    write: (text) => {
      writtenWhenSet += text;
    },
  });
  assert.equal(writtenWhenSet, '');
  assert.equal(readFileSync(summaryPath, 'utf8'), `# Existing summary\n${withSummary.markdown}`);

  let writtenWhenUnset = '';
  const withoutSummary = reportBundleSize(dir, {
    summaryPath: undefined,
    write: (text) => {
      writtenWhenUnset += text;
    },
  });
  assert.equal(writtenWhenUnset, withoutSummary.markdown);
  assert.match(writtenWhenUnset, /\| Asset \| Kind \| Raw \| Gzip \(level 9\) \|/);
});

test('throws and exits non-zero with a clear message when index.html is missing', (t) => {
  const dir = makeTempDir(t);

  assert.throws(() => analyzeBundle(dir), /Missing .*index\.html/);

  const result = spawnSync(process.execPath, [SCRIPT_PATH, dir], { encoding: 'utf8' });
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /Missing .*index\.html/);
});
