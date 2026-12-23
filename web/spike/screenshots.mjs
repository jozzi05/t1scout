// Screenshots for RESULTS.md: each library's chart card in the clean and the fancy style, desktop light + dark
// (24 h, hovering), desktop 3 h (shaped marks) and phone light + dark, put side by side into one PNG per view.
// Usage: node spike/screenshots.mjs [out-dir]   (needs `pnpm spike:interaction:build`)
import { createReadStream, existsSync, mkdirSync, readFileSync, rmSync } from 'node:fs';
import { createServer } from 'node:http';
import { extname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';

import { chromium, devices } from 'playwright';

const DIST = fileURLToPath(new URL('./dist/', import.meta.url));
const [out = fileURLToPath(new URL('./screenshots/', import.meta.url))] = process.argv.slice(2);
const tmp = join(out, 'tmp');
mkdirSync(tmp, { recursive: true });
const TYPES = {
  '.html': 'text/html',
  '.js': 'text/javascript',
  '.css': 'text/css',
  '.woff2': 'font/woff2',
};
const server = createServer((req, res) => {
  const file = join(
    DIST,
    normalize(new URL(req.url, 'http://x').pathname).replace(/\/$/, '/index.html'),
  );
  if (!file.startsWith(DIST) || !existsSync(file)) return res.writeHead(404).end();
  res.writeHead(200, { 'content-type': TYPES[extname(file)] ?? 'application/octet-stream' });
  createReadStream(file).pipe(res);
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const base = `http://127.0.0.1:${server.address().port}/`;
const browser = await chromium.launch({ channel: 'chromium' });

const LIBS = ['echarts', 'uplot', 'recharts'];
const DESKTOP = { viewport: { width: 1000, height: 900 } };
const SHOTS = [
  { name: 'desktop-light', ctx: DESKTOP, theme: 'light', hover: 0.62 },
  { name: 'desktop-dark', ctx: DESKTOP, theme: 'dark', hover: 0.62 },
  { name: 'desktop-3h', ctx: DESKTOP, theme: 'light', preset: 'preset-3', hover: 0.5 },
  { name: 'phone-light', ctx: devices['Pixel 7'], theme: 'light' },
  { name: 'phone-dark', ctx: devices['Pixel 7'], theme: 'dark' },
];
for (const style of ['clean', 'fancy']) {
  for (const s of SHOTS) {
    for (const lib of LIBS) {
      const ctx = await browser.newContext(s.ctx);
      const page = await ctx.newPage();
      await page.goto(`${base}?lib=${lib}&theme=${s.theme}&style=${style}`);
      await page.waitForFunction((l) => window.__spike?.ready?.[l], lib);
      if (s.preset) await page.getByTestId(s.preset).click();
      // ECharts' first-draw animation (fancy) takes 700 ms.
      await page.waitForTimeout(1100);
      if (s.hover) {
        const box = await page.getByTestId('plot').boundingBox();
        await page.mouse.move(box.x + box.width * s.hover, box.y + box.height * 0.35);
        await page.waitForTimeout(400);
      }
      await page
        .getByTestId(`chart-${lib}`)
        .screenshot({ path: join(tmp, `${style}-${s.name}-${lib}.png`), animations: 'disabled' });
      await ctx.close();
    }
  }
}

// Side by side: one PNG per style and view with the three libraries in a row.
const page = await browser.newPage({ viewport: { width: 400, height: 300 } });
const img = (f) => `data:image/png;base64,${readFileSync(join(tmp, f)).toString('base64')}`;
for (const style of ['clean', 'fancy'])
  for (const s of SHOTS) {
    await page.setContent(
      `<body style="margin:0;display:flex;gap:12px;padding:12px;background:${s.theme === 'dark' ? '#111' : '#eee'};width:max-content">${LIBS.map((l) => `<img src="${img(`${style}-${s.name}-${l}.png`)}">`).join('')}</body>`,
    );
    await page.locator('body').screenshot({ path: join(out, `${style}-${s.name}.png`) });
  }
if (!process.env.KEEP) rmSync(tmp, { recursive: true });
await browser.close();
server.close();
