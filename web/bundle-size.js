// Reports initial and lazy web bundle sizes from `web/dist` (Node built-ins only).
// Run directly via `node bundle-size.js [distDir]` (or `mise run report:bundle-size`).
// Appends a Markdown table to `$GITHUB_STEP_SUMMARY` when set, or writes to stdout otherwise.
import { appendFileSync, existsSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { gzipSync } from 'node:zlib';

const byName = (a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0);

/** Measure raw and gzip (level 9) byte sizes for a file. */
function measureFile(rootDir, relativePath) {
  const fullPath = path.join(rootDir, relativePath);
  const content = readFileSync(fullPath);
  return {
    name: relativePath,
    raw: content.length,
    gzip: gzipSync(content, { level: 9 }).length,
  };
}

function sumSizes(items) {
  return items.reduce((acc, item) => ({ raw: acc.raw + item.raw, gzip: acc.gzip + item.gzip }), {
    raw: 0,
    gzip: 0,
  });
}

function formatBytes(bytes) {
  return `${(bytes / 1000).toFixed(2)} kB (${bytes} B)`;
}

function formatMarkdown({ initial, lazy, fonts, totals }) {
  const fontWord = fonts.length === 1 ? 'file' : 'files';
  const lines = [
    '## Web bundle size',
    '',
    '| Asset | Kind | Raw | Gzip (level 9) |',
    '| --- | --- | ---: | ---: |',
    ...initial.map(
      (a) => `| \`${a.name}\` | initial | ${formatBytes(a.raw)} | ${formatBytes(a.gzip)} |`,
    ),
    `| **Initial total (JS + CSS)** | — | **${formatBytes(totals.initial.raw)}** | **${formatBytes(totals.initial.gzip)}** |`,
    ...lazy.map((a) => `| \`${a.name}\` | lazy | ${formatBytes(a.raw)} | ${formatBytes(a.gzip)} |`),
    `| **Lazy chunks (${lazy.length})** | — | **${formatBytes(totals.lazy.raw)}** | **${formatBytes(totals.lazy.gzip)}** |`,
    '',
    `Fonts referenced by initial CSS (${fonts.length} \`.woff2\` ${fontWord}, excluded from initial JS + CSS total — browsers fetch only needed Unicode subsets): ${formatBytes(totals.fonts.raw)} raw (gzip n/a: woff2 is already compressed).`,
  ];
  return `${lines.join('\n')}\n`;
}

/**
 * Walk static `imports` from `startKeys`, including the starts themselves.
 * `seen` holds manifest keys so import cycles terminate. Missing keys are skipped.
 */
function walkChunks(manifest, startKeys) {
  const seen = new Set();
  const chunks = [];

  function visit(key) {
    if (seen.has(key)) return;
    seen.add(key);
    const chunk = manifest[key];
    if (!chunk) return;
    chunks.push(chunk);
    for (const imported of chunk.imports ?? []) {
      visit(imported);
    }
  }

  for (const key of startKeys) {
    visit(key);
  }
  return { seen, chunks };
}

function measuredByFile(rootDir, relativePaths) {
  const byFile = new Map();
  for (const relativePath of relativePaths) {
    if (byFile.has(relativePath)) continue;
    byFile.set(relativePath, measureFile(rootDir, relativePath));
  }
  return [...byFile.values()].sort(byName);
}

function readManifest(distDir) {
  const manifestPath = path.join(distDir, '.vite', 'manifest.json');
  if (!existsSync(manifestPath)) {
    throw new Error(`Missing ${manifestPath}: build the web UI first (e.g. mise run build:web)`);
  }
  return JSON.parse(readFileSync(manifestPath, 'utf8'));
}

/**
 * Analyze a built Vite `distDir` and return deterministic bundle-size data and Markdown.
 *
 * Reads `dist/.vite/manifest.json` (`build.manifest`). Initial assets are the entry chunks, every
 * chunk reachable from them by static `imports`, and those chunks' CSS. Lazy assets are every
 * other JS chunk in the manifest.
 * `.woff2` files listed in the `assets` of initial chunks are reported separately and excluded from
 * initial JS + CSS totals.
 */
export function analyzeBundle(distDir, { fontRoot = distDir } = {}) {
  const manifest = readManifest(distDir);
  const entryKeys = Object.keys(manifest).filter((key) => manifest[key]?.isEntry);
  const initialWalk = walkChunks(manifest, entryKeys);

  const initialPaths = [];
  const fontPaths = [];
  for (const chunk of initialWalk.chunks) {
    if (chunk.file?.endsWith('.js')) {
      initialPaths.push(chunk.file);
    }
    for (const css of chunk.css ?? []) {
      initialPaths.push(css);
    }
    for (const asset of chunk.assets ?? []) {
      if (asset.toLowerCase().endsWith('.woff2')) {
        fontPaths.push(asset);
      }
    }
  }

  const initialFiles = new Set(initialPaths);
  const lazyPaths = Object.values(manifest)
    .map((chunk) => chunk?.file)
    .filter((file) => file?.endsWith('.js') && !initialFiles.has(file));

  const initial = measuredByFile(distDir, initialPaths);
  const lazy = measuredByFile(distDir, lazyPaths);
  const fonts = measuredByFile(fontRoot, fontPaths);

  const totals = {
    initial: sumSizes(initial),
    lazy: sumSizes(lazy),
    fonts: sumSizes(fonts),
  };

  const markdown = formatMarkdown({ initial, lazy, fonts, totals });
  return { initial, lazy, fonts, totals, markdown };
}

/**
 * Compute the bundle-size report and append Markdown to `summaryPath` when set,
 * or write it to stdout (via `write`) when unset.
 */
export function reportBundleSize(
  distDir,
  { summaryPath, fontRoot = distDir, write = (text) => process.stdout.write(text) } = {},
) {
  const report = analyzeBundle(distDir, { fontRoot });
  if (summaryPath) {
    appendFileSync(summaryPath, report.markdown, 'utf8');
  } else {
    write(report.markdown);
  }
  return report;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    const distDir = process.argv[2]
      ? path.resolve(process.argv[2])
      : path.resolve(import.meta.dirname, 'dist');
    reportBundleSize(distDir, { summaryPath: process.env.GITHUB_STEP_SUMMARY });
  } catch (error) {
    process.stderr.write(`${error instanceof Error ? error.message : String(error)}\n`);
    process.exitCode = 1;
  }
}
