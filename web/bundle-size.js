// Reports initial and lazy web bundle sizes from `web/dist` (Node built-ins only).
// Run directly via `node bundle-size.js [distDir]` (or `mise run report:bundle-size`).
// Appends a Markdown table to `$GITHUB_STEP_SUMMARY` when set, or writes to stdout otherwise.
import { appendFileSync, existsSync, readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { gzipSync } from 'node:zlib';

const byName = (a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0);

/** Parse HTML tag attributes into a lowercased key-value object. */
function parseAttributes(tag) {
  const attrs = {};
  const attrPattern =
    /([a-zA-Z_:][-a-zA-Z0-9_:.]*)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`]+)))?/g;
  // Skip the opening `<tagName`.
  const body = tag.replace(/^<\s*[a-zA-Z0-9-]+/, '').replace(/\/?>$/, '');
  for (const match of body.matchAll(attrPattern)) {
    const key = match[1].toLowerCase();
    attrs[key] = match[2] ?? match[3] ?? match[4] ?? '';
  }
  return attrs;
}

/**
 * Normalize an `/assets/...` URL to a relative `assets/...` path, or `null` for non-asset URLs.
 * Assumes the default Vite `base` of `/`; a different base would make every asset look external.
 */
function toAssetPath(rawUrl) {
  const clean = rawUrl.split(/[?#]/, 1)[0];
  return clean.startsWith('/assets/') ? clean.slice(1) : null;
}

/** Measure raw and gzip (level 9) byte sizes for a file. */
function measureFile(rootDir, relativePath) {
  const fullPath = path.join(rootDir, relativePath);
  const content = readFileSync(fullPath);
  return {
    name: relativePath,
    raw: content.length,
    gzip: gzipSync(content, { level: 9 }).length,
    content,
  };
}

/** Extract `.woff2` URLs referenced by a CSS file as normalized relative paths. */
function extractWoff2Paths(cssText, cssAssetPath) {
  const urls = new Set();
  const urlPattern = /url\(\s*(?:"([^"]+)"|'([^']+)'|([^)"'\s]+))\s*\)/gi;
  const cssDir = path.posix.dirname(cssAssetPath);
  for (const match of cssText.matchAll(urlPattern)) {
    const raw = match[1] ?? match[2] ?? match[3] ?? '';
    const clean = raw.split(/[?#]/, 1)[0];
    if (!clean.toLowerCase().endsWith('.woff2')) continue;
    const normalized = clean.startsWith('/')
      ? clean.slice(1)
      : path.posix.normalize(path.posix.join(cssDir, clean));
    urls.add(normalized);
  }
  return urls;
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
 * Analyze a built Vite `distDir` and return deterministic bundle-size data and Markdown.
 *
 * Initial assets are `<script type="module" src="/assets/...">`, `<link rel="modulepreload" href="/assets/...">`,
 * and `<link rel="stylesheet" href="/assets/...">` in `index.html`. Remaining `assets/*.js` files are
 * reported as lazy route chunks. `.woff2` fonts referenced by initial CSS are reported separately and
 * excluded from initial JS + CSS totals.
 */
export function analyzeBundle(distDir, { fontRoot = distDir } = {}) {
  const indexPath = path.join(distDir, 'index.html');
  if (!existsSync(indexPath)) {
    throw new Error(`Missing ${indexPath}: build the web UI first (e.g. mise run build:web)`);
  }

  const html = readFileSync(indexPath, 'utf8');
  const initialPaths = new Set();

  for (const [tag] of html.matchAll(/<script\b[^>]*>/gi)) {
    const attrs = parseAttributes(tag);
    if (attrs.type?.toLowerCase() === 'module' && attrs.src) {
      const asset = toAssetPath(attrs.src);
      if (asset) initialPaths.add(asset);
    }
  }

  for (const [tag] of html.matchAll(/<link\b[^>]*>/gi)) {
    const attrs = parseAttributes(tag);
    const rels = (attrs.rel ?? '').toLowerCase().split(/\s+/);
    if ((rels.includes('modulepreload') || rels.includes('stylesheet')) && attrs.href) {
      const asset = toAssetPath(attrs.href);
      if (asset) initialPaths.add(asset);
    }
  }

  const fontPaths = new Set();
  const initial = [...initialPaths]
    .map((assetPath) => {
      const measured = measureFile(distDir, assetPath);
      if (assetPath.toLowerCase().endsWith('.css')) {
        for (const fontPath of extractWoff2Paths(measured.content.toString('utf8'), assetPath)) {
          fontPaths.add(fontPath);
        }
      }
      return { name: measured.name, raw: measured.raw, gzip: measured.gzip };
    })
    .sort(byName);

  const lazy = [];
  const assetsDir = path.join(distDir, 'assets');
  if (existsSync(assetsDir)) {
    for (const entry of readdirSync(assetsDir, { withFileTypes: true })) {
      if (!entry.isFile() || !entry.name.endsWith('.js')) continue;
      const assetPath = `assets/${entry.name}`;
      if (initialPaths.has(assetPath)) continue;
      const measured = measureFile(distDir, assetPath);
      lazy.push({ name: measured.name, raw: measured.raw, gzip: measured.gzip });
    }
  }
  lazy.sort(byName);

  const fonts = [...fontPaths]
    .map((fontPath) => {
      const measured = measureFile(fontRoot, fontPath);
      return { name: measured.name, raw: measured.raw, gzip: measured.gzip };
    })
    .sort(byName);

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
