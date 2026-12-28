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

function writeManifest(root, manifest) {
  writeFixture(root, '.vite/manifest.json', `${JSON.stringify(manifest, null, 2)}\n`);
}

test('classifies an entry with a 2-level static import chain and CSS as initial, sorted, with totals', (t) => {
  const dir = makeTempDir(t);
  const entrySize = writeFixture(dir, 'assets/z-entry.js', 'console.log("entry");'.repeat(20));
  const midSize = writeFixture(dir, 'assets/a-mid.js', 'export const mid = 1;'.repeat(15));
  const leafSize = writeFixture(dir, 'assets/m-leaf.js', 'export const leaf = 1;'.repeat(12));
  const cssSize = writeFixture(
    dir,
    'assets/m-styles.css',
    'body{margin:0;color:black;}'.repeat(10),
  );
  writeManifest(dir, {
    'index.html': {
      file: 'assets/z-entry.js',
      isEntry: true,
      imports: ['_a-mid.js'],
      css: ['assets/m-styles.css'],
    },
    '_a-mid.js': {
      file: 'assets/a-mid.js',
      imports: ['_m-leaf.js'],
    },
    '_m-leaf.js': {
      file: 'assets/m-leaf.js',
    },
  });

  const first = analyzeBundle(dir);
  const second = analyzeBundle(dir);

  assert.deepEqual(
    first.initial.map((a) => a.name),
    ['assets/a-mid.js', 'assets/m-leaf.js', 'assets/m-styles.css', 'assets/z-entry.js'],
  );
  assert.deepEqual(first.lazy, []);
  assert.deepEqual(first.totals.initial, {
    raw: midSize.raw + leafSize.raw + cssSize.raw + entrySize.raw,
    gzip: midSize.gzip + leafSize.gzip + cssSize.gzip + entrySize.gzip,
  });
  assert.equal(first.markdown, second.markdown);

  const midIdx = first.markdown.indexOf('`assets/a-mid.js`');
  const leafIdx = first.markdown.indexOf('`assets/m-leaf.js`');
  const cssIdx = first.markdown.indexOf('`assets/m-styles.css`');
  const entryIdx = first.markdown.indexOf('`assets/z-entry.js`');
  assert.ok(midIdx > 0 && midIdx < leafIdx && leafIdx < cssIdx && cssIdx < entryIdx);
  assert.match(first.markdown, new RegExp(`${first.totals.initial.raw} B`));
});

test('classifies a dynamic-entry chunk and a chunk reachable only from it by static import as lazy', (t) => {
  const dir = makeTempDir(t);
  writeFixture(dir, 'assets/entry.js', 'console.log("entry");');
  const lazySize = writeFixture(dir, 'assets/lazy-page.js', 'export const page = 1;'.repeat(8));
  const sharedLazySize = writeFixture(
    dir,
    'assets/lazy-shared.js',
    'export const shared = 1;'.repeat(6),
  );
  writeManifest(dir, {
    'index.html': {
      file: 'assets/entry.js',
      isEntry: true,
      dynamicImports: ['src/pages/LazyPage.tsx'],
    },
    'src/pages/LazyPage.tsx': {
      file: 'assets/lazy-page.js',
      isDynamicEntry: true,
      imports: ['_lazy-shared.js'],
    },
    '_lazy-shared.js': {
      file: 'assets/lazy-shared.js',
    },
  });

  const report = analyzeBundle(dir);
  assert.deepEqual(
    report.initial.map((a) => a.name),
    ['assets/entry.js'],
  );
  assert.deepEqual(
    report.lazy.map((a) => a.name),
    ['assets/lazy-page.js', 'assets/lazy-shared.js'],
  );
  assert.deepEqual(report.totals.lazy, {
    raw: lazySize.raw + sharedLazySize.raw,
    gzip: lazySize.gzip + sharedLazySize.gzip,
  });
});

test('counts a chunk imported by both the entry and a lazy chunk once as initial', (t) => {
  const dir = makeTempDir(t);
  const entrySize = writeFixture(dir, 'assets/entry.js', 'console.log("entry");');
  const sharedSize = writeFixture(dir, 'assets/shared.js', 'export const shared = 1;'.repeat(10));
  writeFixture(dir, 'assets/lazy-page.js', 'export const page = 1;');
  writeManifest(dir, {
    'index.html': {
      file: 'assets/entry.js',
      isEntry: true,
      imports: ['_shared.js'],
      dynamicImports: ['src/pages/LazyPage.tsx'],
    },
    '_shared.js': {
      file: 'assets/shared.js',
    },
    'src/pages/LazyPage.tsx': {
      file: 'assets/lazy-page.js',
      isDynamicEntry: true,
      imports: ['_shared.js'],
    },
  });

  const report = analyzeBundle(dir);
  assert.deepEqual(
    report.initial.map((a) => a.name),
    ['assets/entry.js', 'assets/shared.js'],
  );
  assert.deepEqual(
    report.lazy.map((a) => a.name),
    ['assets/lazy-page.js'],
  );
  assert.equal(report.initial.filter((a) => a.name === 'assets/shared.js').length, 1);
  assert.deepEqual(report.totals.initial, {
    raw: entrySize.raw + sharedSize.raw,
    gzip: entrySize.gzip + sharedSize.gzip,
  });
});

test('does not loop when two chunks import each other and counts each once', (t) => {
  const dir = makeTempDir(t);
  const entrySize = writeFixture(dir, 'assets/entry.js', 'console.log("entry");');
  const aSize = writeFixture(dir, 'assets/a.js', 'export const a = 1;'.repeat(8));
  const bSize = writeFixture(dir, 'assets/b.js', 'export const b = 1;'.repeat(8));
  writeManifest(dir, {
    'index.html': {
      file: 'assets/entry.js',
      isEntry: true,
      imports: ['_a.js'],
    },
    '_a.js': {
      file: 'assets/a.js',
      imports: ['_b.js'],
    },
    '_b.js': {
      file: 'assets/b.js',
      imports: ['_a.js'],
    },
  });

  const report = analyzeBundle(dir);
  assert.deepEqual(
    report.initial.map((a) => a.name),
    ['assets/a.js', 'assets/b.js', 'assets/entry.js'],
  );
  assert.equal(report.initial.length, 3);
  assert.deepEqual(report.totals.initial, {
    raw: aSize.raw + bSize.raw + entrySize.raw,
    gzip: aSize.gzip + bSize.gzip + entrySize.gzip,
  });
});

test('reports .woff2 files listed in the entry assets as fonts, excluded from initial totals, and ignores .svg assets', (t) => {
  const dir = makeTempDir(t);
  const jsSize = writeFixture(dir, 'assets/index.js', 'export const app = true;'.repeat(10));
  const cssSize = writeFixture(dir, 'assets/index.css', 'body{margin:0}');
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
  writeFixture(dir, 'assets/logo.svg', '<svg></svg>');
  writeManifest(dir, {
    'index.html': {
      file: 'assets/index.js',
      isEntry: true,
      css: ['assets/index.css'],
      assets: [
        'assets/inter-latin-wght-normal.woff2',
        'assets/inter-latin-ext-wght-normal.woff2',
        'assets/logo.svg',
      ],
    },
  });

  const report = analyzeBundle(dir);

  assert.deepEqual(
    report.fonts.map((f) => f.name),
    ['assets/inter-latin-ext-wght-normal.woff2', 'assets/inter-latin-wght-normal.woff2'],
  );
  assert.deepEqual(
    report.initial.map((a) => a.name),
    ['assets/index.css', 'assets/index.js'],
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
  assert.equal(report.markdown.includes('logo.svg'), false);
});

test('does not treat a .woff2 listed only in a lazy chunk assets as a font', (t) => {
  const dir = makeTempDir(t);
  writeFixture(dir, 'assets/entry.js', 'console.log("entry");');
  writeFixture(dir, 'assets/lazy-page.js', 'export const page = 1;');
  writeFixture(dir, 'assets/lazy-only.woff2', Buffer.alloc(512, 3));
  writeManifest(dir, {
    'index.html': {
      file: 'assets/entry.js',
      isEntry: true,
      dynamicImports: ['src/pages/LazyPage.tsx'],
    },
    'src/pages/LazyPage.tsx': {
      file: 'assets/lazy-page.js',
      isDynamicEntry: true,
      assets: ['assets/lazy-only.woff2'],
    },
  });

  const report = analyzeBundle(dir);
  assert.deepEqual(report.fonts, []);
  assert.equal(report.totals.fonts.raw, 0);
  assert.equal(report.markdown.includes('lazy-only.woff2'), false);
});

test('appends Markdown table to GITHUB_STEP_SUMMARY when set, and prints to stdout when unset', (t) => {
  const dir = makeTempDir(t);
  writeFixture(dir, 'assets/index.js', 'console.log("hi");');
  writeManifest(dir, {
    'index.html': {
      file: 'assets/index.js',
      isEntry: true,
    },
  });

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

test('throws and exits non-zero with the manifest path when the build manifest is missing', (t) => {
  const dir = makeTempDir(t);
  const manifestPath = path.join(dir, '.vite', 'manifest.json');

  assert.throws(
    () => analyzeBundle(dir),
    (error) => {
      assert.ok(error instanceof Error);
      assert.match(error.message, /Missing /);
      assert.ok(error.message.includes(manifestPath));
      assert.match(error.message, /build the web UI first/);
      return true;
    },
  );

  const result = spawnSync(process.execPath, [SCRIPT_PATH, dir], { encoding: 'utf8' });
  assert.notEqual(result.status, 0);
  assert.ok(result.stderr.includes(manifestPath));
  assert.match(result.stderr, /build the web UI first/);
});
