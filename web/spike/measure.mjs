// Measures the interactive chart page (#302 spike) in headless Chromium: frame times during a scripted pan and
// zoom, tooltip latency, CSP violations under the app's policy, and the gzip size each library adds.
// Run `pnpm spike:interaction:build` first, then `pnpm spike:interaction:measure [runs]`. Optional filters (comma
// lists): LIBS=uplot STYLES=clean PROFILES=phone.
// Writes spike/dist/measurements.json and prints a Markdown summary.
import { createReadStream, existsSync, readFileSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { extname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';
import { gzipSync } from 'node:zlib';

import { chromium, devices } from 'playwright';

const DIST = fileURLToPath(new URL('./dist/', import.meta.url));
const UI_RS = fileURLToPath(new URL('../../crates/t1scout/src/ui.rs', import.meta.url));
const ALL_LIBS = ['echarts', 'uplot', 'recharts'];
const only = (name, all) => process.env[name]?.split(',') ?? all;
const LIBS = only('LIBS', ALL_LIBS);
const STYLES = only('STYLES', ['clean', 'fancy']);
/** Range sliders: ECharts dataZoom slider, our uPlot slider, the Recharts Brush. */
const SLIDER_LIBS = ['echarts', 'uplot', 'recharts'];
// The data range, as in data.ts (14 days of 5-minute readings ending 22 Dec 2026 12:00 UTC).
const DATA_END = Date.UTC(2026, 11, 22, 12, 0);
const DATA_START = DATA_END - (14 * 24 * 60 - 5) * 60_000;
const FULL = DATA_END - DATA_START;
const RUNS = Number(process.argv[2] ?? 5);
const FRAME = 1000 / 60;

// The policy straight from the server source, so this can't drift from what the app ships with.
const rs = readFileSync(UI_RS, 'utf8');
const literal = /CONTENT_SECURITY_POLICY: &str = "([^"]*)"/s.exec(rs)?.[1];
if (!literal) throw new Error('CONTENT_SECURITY_POLICY not found in ui.rs');
const CSP = literal.replace(/\\\n\s*/g, '');

// ---------------------------------------------------------------------------------------------------------------
// Added gzip size per library: its lazy chunk and everything it imports, minus the page's own entry chunk.
function sizes() {
  const manifest = JSON.parse(readFileSync(join(DIST, '.vite/manifest.json'), 'utf8'));
  const gz = (file) => gzipSync(readFileSync(join(DIST, file)), { level: 9 }).length;
  const out = {};
  for (const lib of ALL_LIBS) {
    const seen = new Set();
    const files = new Set();
    const walk = (key) => {
      if (seen.has(key) || key === 'index.html') return;
      seen.add(key);
      const c = manifest[key];
      files.add(c.file);
      for (const css of c.css ?? []) files.add(css);
      for (const i of c.imports ?? []) walk(i);
    };
    walk(`charts/${lib}.tsx`);
    const list = [...files];
    out[lib] = {
      files: list,
      raw: list.reduce((s, f) => s + readFileSync(join(DIST, f)).length, 0),
      gzip: list.reduce((s, f) => s + gz(f), 0),
    };
  }
  return out;
}

// ---------------------------------------------------------------------------------------------------------------
// In-page probes: a rAF frame recorder, long-animation-frame and event-timing observers, tooltip latency.
const PROBES = () => {
  const s = (window.__probe = {
    frames: [],
    loaf: [],
    events: [],
    recording: false,
    lat: null,
    armed: false,
  });
  const tick = (t) => {
    if (s.recording) s.frames.push(t);
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
  new PerformanceObserver((l) => {
    // Kept with their start time: entries can be delivered after the frame, so record() filters by time.
    for (const e of l.getEntries()) s.loaf.push({ start: e.startTime, duration: e.duration });
  }).observe({ type: 'long-animation-frame', buffered: false });
  new PerformanceObserver((l) => {
    for (const e of l.getEntries())
      if (e.interactionId)
        s.events.push({ id: e.interactionId, name: e.name, duration: e.duration });
  }).observe({ type: 'event', durationThreshold: 16, buffered: false });
  // Tooltip latency: input event timestamp → first DOM change of the tooltip → next animation frame.
  let t0 = 0;
  const arm = (e) => {
    if (!s.armed || t0) return;
    t0 = e.timeStamp;
  };
  // The first event of the interaction wins: pointerdown for taps (ECharts shows the tooltip on touchstart).
  document.addEventListener('pointerdown', arm, { capture: true });
  document.addEventListener('pointermove', arm, { capture: true });
  document.addEventListener('pointerup', arm, { capture: true });
  const inTip = (n) => n instanceof Element && n.closest('.spike-tooltip') !== null;
  const hasTip = (n) =>
    n instanceof Element &&
    (n.matches('.spike-tooltip') || n.querySelector('.spike-tooltip') !== null);
  const watch = new MutationObserver((records) => {
    if (!s.armed || !t0) return;
    const hit = records.some(
      (r) =>
        inTip(r.target.nodeType === 1 ? r.target : r.target.parentElement) ||
        [...r.addedNodes].some(hasTip),
    );
    if (!hit) return;
    s.armed = false;
    const start = t0;
    requestAnimationFrame(() => {
      s.lat = performance.now() - start;
    });
  });
  // The init script runs before the document exists.
  document.addEventListener('DOMContentLoaded', () => {
    watch.observe(document.body, {
      subtree: true,
      childList: true,
      attributes: true,
      characterData: true,
    });
  });
  s.tipVisible = () =>
    [...document.querySelectorAll('.spike-tooltip')].some((el) => {
      const cs = getComputedStyle(el);
      return (
        !el.hidden && cs.display !== 'none' && cs.visibility !== 'hidden' && Number(cs.opacity) > 0
      );
    });
  s.arm = () => {
    t0 = 0;
    s.lat = null;
    s.events = [];
    s.armed = true;
  };
};

// ---------------------------------------------------------------------------------------------------------------
const TYPES = {
  '.html': 'text/html',
  '.js': 'text/javascript',
  '.css': 'text/css',
  '.woff2': 'font/woff2',
};
const server = createServer((req, res) => {
  const path = normalize(decodeURIComponent(new URL(req.url, 'http://x').pathname));
  const file = join(DIST, path.endsWith('/') ? `${path}index.html` : path);
  if (!file.startsWith(DIST) || !existsSync(file)) return res.writeHead(404).end();
  res.writeHead(200, {
    'content-type': TYPES[extname(file)] ?? 'application/octet-stream',
    'content-security-policy': CSP,
  });
  createReadStream(file).pipe(res);
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const base = `http://127.0.0.1:${server.address().port}/`;

// New headless mode (full Chromium), closer to real Chrome than the headless shell.
const browser = await chromium.launch({ channel: 'chromium' });
const csp = { violations: new Set(), refused: new Set(), failed: new Set(), errors: new Set() };

const PROFILES = {
  desktop: {
    context: { viewport: { width: 1280, height: 900 }, deviceScaleFactor: 1 },
    throttle: 1,
  },
  phone: { context: { ...devices['Pixel 7'] }, throttle: 4 },
};

async function open(profile, lib, style = 'clean') {
  const ctx = await browser.newContext(PROFILES[profile].context);
  await ctx.addInitScript(PROBES);
  const page = await ctx.newPage();
  page.on('console', (m) => {
    if (/Refused to|Content Security Policy/i.test(m.text())) csp.refused.add(m.text());
    else if (m.type() === 'error') csp.errors.add(m.text());
  });
  page.on('pageerror', (e) => csp.errors.add(String(e)));
  page.on('response', (r) => {
    if (r.status() >= 400) csp.failed.add(`${String(r.status())} ${new URL(r.url()).pathname}`);
  });
  page.on('requestfailed', (r) => csp.failed.add(`${r.url()} ${r.failure()?.errorText}`));
  const cdp = await ctx.newCDPSession(page);
  await page.goto(`${base}?lib=${lib}&style=${style}`);
  await page.waitForFunction((l) => window.__spike?.ready?.[l], lib, { timeout: 30_000 });
  // Fancy ECharts animates its first draw (700 ms).
  await page.waitForTimeout(style === 'fancy' ? 1000 : 300);
  const box = await page.getByTestId('plot').boundingBox();
  // Warm-up on this page (the interaction code's first run: JIT, lazy paths), then back to the 24 h view.
  await warmUp(page, cdp, box, profile);
  if (PROFILES[profile].throttle > 1)
    await cdp.send('Emulation.setCPUThrottlingRate', { rate: PROFILES[profile].throttle });
  return { ctx, page, cdp, box };
}

async function warmUp(page, cdp, box, profile) {
  const y = box.y + box.height * 0.4;
  const cx = box.x + box.width * 0.5;
  if (profile === 'phone') {
    await touch(cdp, 'touchStart', [{ x: cx, y, id: 1 }]);
    for (let i = 1; i <= 10; i++) await touch(cdp, 'touchMove', [{ x: cx + i * 8, y, id: 1 }]);
    await touch(cdp, 'touchEnd', []);
    const two = (d) => [
      { x: cx - d / 2, y, id: 1 },
      { x: cx + d / 2, y, id: 2 },
    ];
    await touch(cdp, 'touchStart', two(60));
    for (let i = 1; i <= 10; i++) await touch(cdp, 'touchMove', two(60 + i * 6));
    await touch(cdp, 'touchEnd', []);
  } else {
    await mouse(cdp, 'mouseMoved', cx, y, { buttons: 0 });
    await mouse(cdp, 'mousePressed', cx, y, { clickCount: 1 });
    for (let i = 1; i <= 10; i++) await mouse(cdp, 'mouseMoved', cx + i * 8, y);
    await mouse(cdp, 'mouseReleased', cx + 80, y, { clickCount: 1 });
    for (const dy of [-120, -120, 120, 120])
      await mouse(cdp, 'mouseWheel', cx, y, { buttons: 0, deltaX: 0, deltaY: dy });
    await mouse(cdp, 'mouseMoved', 2, 2, { buttons: 0 });
  }
  await page.waitForTimeout(200);
  await page.getByTestId('preset-24').click();
  // Fancy preset transitions take 250–300 ms.
  await page.waitForTimeout(600);
}

async function close({ ctx, page }) {
  for (const v of await page.evaluate(() => window.__spike.violations)) csp.violations.add(v);
  await ctx.close();
}

/** Sends inputs on a fixed wall-clock schedule without waiting for each to be handled (so a slow page can't slow the input down). */
async function schedule(count, everyMs, send) {
  const t0 = performance.now();
  const pending = [];
  for (let i = 0; i < count; i++) {
    const due = t0 + i * everyMs;
    const wait = due - performance.now();
    if (wait > 0) await new Promise((r) => setTimeout(r, wait));
    pending.push(send(i));
  }
  await Promise.all(pending);
  const ms = performance.now() - t0;
  // Lag: how far the last send ended behind its slot (CDP may serialise sends).
  return { events: count, ms, lagMs: ms - (count - 1) * everyMs };
}

async function record(page, run) {
  const before = await page.evaluate(() => {
    window.__probe.frames = [];
    window.__probe.recording = true;
    window.__probe.t0 = performance.now();
    return {
      w: window.__spike.window,
      updates: window.__spike.windowUpdates,
      scrollY,
      scale: visualViewport?.scale ?? 1,
    };
  });
  const input = await run();
  await page.waitForTimeout(150);
  const r = await page.evaluate(() => {
    window.__probe.recording = false;
    const t0 = window.__probe.t0;
    return {
      frames: window.__probe.frames,
      loaf: window.__probe.loaf.filter((e) => e.start >= t0).map((e) => e.duration),
      scrollY,
      scale: visualViewport?.scale ?? 1,
      w: window.__spike.window,
      updates: window.__spike.windowUpdates,
    };
  });
  const intervals = r.frames.slice(1).map((t, i) => t - r.frames[i]);
  const sorted = [...intervals].sort((a, b) => a - b);
  const q = (p) => sorted[Math.min(sorted.length - 1, Math.floor(p * sorted.length))] ?? 0;
  const seconds = (r.frames.at(-1) - r.frames[0]) / 1000;
  return {
    input,
    frames: intervals.length,
    p50: q(0.5),
    p95: q(0.95),
    max: sorted.at(-1) ?? 0,
    // Missed vsyncs: a 50 ms frame means 2 frames that were never shown.
    dropped: intervals.reduce((s, d) => s + Math.max(0, Math.round(d / FRAME) - 1), 0),
    loafCount: r.loaf.length,
    loafMs: r.loaf.reduce((s, d) => s + d, 0),
    windowUpdatesPerSec: (r.updates - before.updates) / seconds,
    changed:
      r.updates > before.updates &&
      (before.w.start !== r.w.start ||
        before.w.end !== r.w.end ||
        (input.zoomedInH ?? Infinity) < (before.w.end - before.w.start) / 3_600_000 - 0.01),
    // Pan: how far the window moved (h, positive = earlier), to check that no input deltas were lost.
    panShiftH: (before.w.start - r.w.start) / 3_600_000,
    endShiftH: (before.w.end - r.w.end) / 3_600_000,
    spanBeforeH: (before.w.end - before.w.start) / 3_600_000,
    // The page itself must not scroll or zoom while the chart handles the gesture.
    pageMoved: before.scrollY !== r.scrollY || before.scale !== r.scale,
    // Desktop zoom: the span after the 20 ticks in; otherwise the span at the end.
    spanAfterH: input.zoomedInH ?? (r.w.end - r.w.start) / 3_600_000,
  };
}

const mouse = (cdp, type, x, y, extra = {}) =>
  cdp.send('Input.dispatchMouseEvent', {
    type,
    x,
    y,
    button: 'left',
    buttons: type === 'mouseReleased' ? 0 : 1,
    ...extra,
  });
const touch = (cdp, type, points) =>
  cdp.send('Input.dispatchTouchEvent', { type, touchPoints: points });

/** Drag on a slider: 60 moves over 1 s from x0 to x1 at height y (mouse on desktop, one finger on the phone). */
async function drag(cdp, profile, x0, x1, y) {
  const x = (i) => x0 + ((x1 - x0) * (i + 1)) / 60;
  if (profile === 'phone') {
    await touch(cdp, 'touchStart', [{ x: x0, y, id: 1 }]);
    const r = await schedule(60, FRAME, (i) => touch(cdp, 'touchMove', [{ x: x(i), y, id: 1 }]));
    await touch(cdp, 'touchEnd', []);
    return r;
  }
  await mouse(cdp, 'mouseMoved', x0, y, { buttons: 0 });
  await mouse(cdp, 'mousePressed', x0, y, { clickCount: 1 });
  const r = await schedule(60, FRAME, (i) => mouse(cdp, 'mouseMoved', x(i), y));
  await mouse(cdp, 'mouseReleased', x1, y, { clickCount: 1 });
  return r;
}

/** Where the slider window is on screen. uPlot: the DOM select box. Recharts: the Brush's SVG slide, travellers and
 * background. ECharts: computed (canvas; slider at left 48, right 16, bottom 8, height 28, as in charts/echarts.tsx). */
async function slider(page, lib, box) {
  if (lib === 'recharts') {
    const slide = await page.locator('.recharts-brush-slide').boundingBox();
    const left = await page.locator('.recharts-brush-traveller').first().boundingBox();
    const track = await page.locator('.recharts-brush > rect').first().boundingBox();
    return {
      y: slide.y + slide.height / 2,
      left: slide.x,
      right: slide.x + slide.width,
      track: track.width,
      grip: left.x + left.width / 2,
    };
  }
  if (lib === 'uplot') {
    const sel = await page.locator('[data-testid=slider] .u-select').boundingBox();
    const track = await page.locator('[data-testid=slider] .u-over').boundingBox();
    return { y: sel.y + sel.height / 2, left: sel.x, right: sel.x + sel.width, track: track.width };
  }
  const w = await page.evaluate(() => window.__spike.window);
  const x0 = box.x + 48;
  const track = box.width - 48 - 16;
  const pos = (t) => x0 + ((t - DATA_START) / FULL) * track;
  return { y: box.y + box.height - 8 - 14, left: pos(w.start), right: pos(w.end), track };
}

/** 3 d window at the end of the data, then drag the slider by 15 % of its track to the left. */
async function sliderScenario(s, profile, lib, part) {
  await s.page.getByTestId('preset-72').click();
  await s.page.waitForTimeout(600);
  const g = await slider(s.page, lib, s.box);
  const dx = -0.15 * g.track;
  // The window body (its middle), or the left grip: just outside the edge for uPlot (its hit area is mostly
  // outside), on the edge for ECharts (its handle is centred on it).
  const x0 =
    part === 'move' ? (g.left + g.right) / 2 : (g.grip ?? g.left - (lib === 'uplot' ? 6 : 0));
  const m = await record(s.page, () => drag(s.cdp, profile, x0, x0 + dx, g.y));
  // Expected: the start moves 15 % of the data range earlier; move keeps the span, the grip keeps the end.
  const expectH = (0.15 * FULL) / 3_600_000;
  m.expectShiftH = expectH;
  m.ok =
    Math.abs(m.panShiftH - expectH) / expectH < 0.1 &&
    (part === 'move' ? Math.abs(m.spanAfterH - m.spanBeforeH) < 0.1 : Math.abs(m.endShiftH) < 0.1);
  return m;
}

const SCENARIOS = {
  // 24 h view → drag from 20 % to 80 % of the plot width over 1 s (60 moves, 16.7 ms apart).
  pan: async ({ page, cdp, box }, profile) => {
    const y = box.y + box.height * 0.4;
    const x0 = box.x + box.width * 0.2;
    const x1 = box.x + box.width * 0.8;
    const x = (i) => x0 + ((x1 - x0) * i) / 59;
    return record(page, async () => {
      if (profile === 'phone') {
        await touch(cdp, 'touchStart', [{ x: x0, y, id: 1 }]);
        const r = await schedule(60, FRAME, (i) =>
          touch(cdp, 'touchMove', [{ x: x(i), y, id: 1 }]),
        );
        await touch(cdp, 'touchEnd', []);
        return r;
      }
      await mouse(cdp, 'mouseMoved', x0, y, { buttons: 0 });
      await mouse(cdp, 'mousePressed', x0, y, { clickCount: 1 });
      const r = await schedule(60, FRAME, (i) => mouse(cdp, 'mouseMoved', x(i), y));
      await mouse(cdp, 'mouseReleased', x1, y, { clickCount: 1 });
      return r;
    });
  },
  // 14 d view → desktop: 20 wheel ticks in at the plot centre then 20 out (50 ms apart, like a notched wheel);
  // phone: a two-finger pinch out from 40 px to 300 px apart over 1 s (60 moves).
  zoom: async ({ page, cdp, box }, profile) => {
    await page.getByTestId('preset-336').click();
    await page.waitForTimeout(300);
    const cx = box.x + box.width * 0.5;
    const cy = box.y + box.height * 0.4;
    return record(page, async () => {
      if (profile === 'phone') {
        const pts = (d) => [
          { x: cx - d / 2, y: cy, id: 1 },
          { x: cx + d / 2, y: cy, id: 2 },
        ];
        await touch(cdp, 'touchStart', pts(40));
        const r = await schedule(60, FRAME, (i) =>
          touch(cdp, 'touchMove', pts(40 + (260 * i) / 59)),
        );
        await touch(cdp, 'touchEnd', []);
        return r;
      }
      await mouse(cdp, 'mouseMoved', cx, cy, { buttons: 0 });
      const wheel = (dy) => () =>
        mouse(cdp, 'mouseWheel', cx, cy, { buttons: 0, deltaX: 0, deltaY: dy });
      const zin = await schedule(20, 50, wheel(-120));
      await page.waitForTimeout(50);
      const zoomedInH = await page.evaluate(
        () => (window.__spike.window.end - window.__spike.window.start) / 3_600_000,
      );
      const zout = await schedule(20, 50, wheel(120));
      return {
        events: zin.events + zout.events,
        ms: zin.ms + zout.ms,
        lagMs: Math.max(zin.lagMs, zout.lagMs),
        zoomedInH,
      };
    });
  },
};

/** Tooltip latency: desktop hover (pointermove), phone tap (pointerup); fresh positions, tooltip hidden in between. */
async function tooltip({ page, cdp, box }, profile) {
  const out = [];
  const events = [];
  let stillVisible = 0;
  const y = box.y + box.height * 0.4;
  const n = profile === 'phone' ? 10 : 20;
  for (let i = 0; i < n; i++) {
    const x = box.x + box.width * (0.15 + (0.7 * i) / (n - 1));
    // Hide: leave the chart (desktop) or tap outside it (phone).
    if (profile === 'phone') await page.touchscreen.tap(5, 5);
    else await mouse(cdp, 'mouseMoved', 2, 2, { buttons: 0 });
    await page.waitForTimeout(350);
    if (await page.evaluate(() => window.__probe.tipVisible())) stillVisible++;
    await page.evaluate(() => window.__probe.arm());
    if (profile === 'phone') await page.touchscreen.tap(x, y);
    else await mouse(cdp, 'mouseMoved', x, y, { buttons: 0 });
    await page
      .waitForFunction(() => window.__probe.lat !== null, null, { timeout: 5000 })
      .catch(() => {});
    out.push(await page.evaluate(() => window.__probe.lat));
    if (profile === 'phone') {
      await page.waitForTimeout(100);
      events.push(
        ...(await page.evaluate(() => window.__probe.events)).map((e) => ({
          ...e,
          id: `${String(i)}/${String(e.id)}`,
        })),
      );
    }
  }
  return { samples: out, eventTiming: events, stillVisible };
}

const median = (xs) => {
  const s = xs.filter((x) => x !== null && Number.isFinite(x)).sort((a, b) => a - b);
  return s.length ? s[Math.floor(s.length / 2)] : null;
};

const results = { csp: CSP, sizes: sizes(), runs: RUNS, data: {} };
SCENARIOS.sliderMove = (s, profile, lib) => sliderScenario(s, profile, lib, 'move');
SCENARIOS.sliderGrip = (s, profile, lib) => sliderScenario(s, profile, lib, 'grip');
const KEYS = [
  'p50',
  'p95',
  'max',
  'dropped',
  'loafCount',
  'loafMs',
  'windowUpdatesPerSec',
  'spanAfterH',
  'spanBeforeH',
  'panShiftH',
  'endShiftH',
  'frames',
];
for (const profile of only('PROFILES', Object.keys(PROFILES))) {
  for (const lib of LIBS) {
    for (const style of STYLES) {
      const r = (results.data[`${profile}/${lib}/${style}`] = {});
      const names = [
        'pan',
        'zoom',
        ...(SLIDER_LIBS.includes(lib) ? ['sliderMove', 'sliderGrip'] : []),
      ];
      for (const name of names) {
        const runs = [];
        // One discarded run, then RUNS measured runs, each on a fresh page (fresh context: cold HTTP and code
        // cache) that first does an unrecorded warm-up gesture (see warmUp).
        for (let i = 0; i <= RUNS; i++) {
          // One retry if the page or browser fails mid-run (the run is then repeated from scratch).
          let m;
          for (let attempt = 0; ; attempt++) {
            try {
              const s = await open(profile, lib, style);
              m = await SCENARIOS[name](s, profile, lib);
              await close(s);
              break;
            } catch (e) {
              if (attempt > 0) throw e;
              console.error('retrying after', String(e).slice(0, 200));
            }
          }
          if (i > 0) runs.push(m);
        }
        r[name] = {
          median: Object.fromEntries(KEYS.map((k) => [k, median(runs.map((x) => x[k]))])),
          allChanged: runs.every((x) => x.changed),
          // Slider runs: the window moved as far as the pointer, span (move) or end (grip) unchanged.
          ...(name.startsWith('slider')
            ? { allOk: runs.every((x) => x.ok), expectShiftH: runs[0]?.expectShiftH }
            : {}),
          pageMoved: runs.some((x) => x.pageMoved),
          maxInputLagMs: Math.max(...runs.map((x) => x.input.lagMs)),
          input: runs.map((x) => x.input),
          runs,
        };
      }
      const tips = [];
      let stillVisible = 0;
      const eventTiming = [];
      for (let i = 0; i < 2; i++) {
        const s = await open(profile, lib, style);
        const t = await tooltip(s, profile);
        tips.push(...t.samples);
        stillVisible += t.stillVisible;
        eventTiming.push(...t.eventTiming.map((e) => ({ ...e, run: i })));
        await close(s);
      }
      const done = tips.filter((x) => x !== null);
      const byId = new Map();
      for (const e of eventTiming) {
        const k = `${String(e.run)}/${String(e.id)}`;
        byId.set(k, Math.max(byId.get(k) ?? 0, e.duration));
      }
      const inp = [...byId.values()];
      r.tooltip = {
        samples: tips.length,
        shown: done.length,
        // Samples where the tooltip was still visible before arming (the "hide" step didn't hide it).
        stillVisible,
        median: median(done),
        p95: [...done].sort((a, b) => a - b)[Math.floor(done.length * 0.95)] ?? null,
        // Event Timing (phone taps): input to next paint per interaction, only those of 16 ms or more are reported.
        tapInteractions: inp.length,
        tapInpMedian: median(inp),
        tapInpMax: inp.length ? Math.max(...inp) : null,
      };
      // Partial results after every library/style, so an interrupted run keeps what it measured.
      writeFileSync(join(DIST, 'measurements.partial.json'), JSON.stringify(results, null, 2));
      console.error(
        profile,
        lib,
        style,
        JSON.stringify(Object.fromEntries(Object.entries(r).map(([k, v]) => [k, v.median ?? v]))),
      );
    }
  }
}

// CSP walk: every tab, both themes and units, presets, under the policy (desktop).
{
  const s = await open('desktop', 'echarts');
  for (const tab of ['echarts', 'uplot', 'recharts', 'all']) {
    await s.page.getByTestId(`tab-${tab}`).click();
    for (const id of [
      'style-fancy',
      'theme-dark',
      'unit-mmol',
      'preset-3',
      'preset-336',
      'pan-earlier',
      'theme-dark',
      'unit-mgdl',
      'reset',
      'style-clean',
    ])
      await s.page.getByTestId(id).click();
    await s.page.waitForTimeout(500);
  }
  await close(s);
}
results.cspCheck = Object.fromEntries(Object.entries(csp).map(([k, v]) => [k, [...v]]));
writeFileSync(join(DIST, 'measurements.json'), JSON.stringify(results, null, 2));

// Markdown summary.
const f = (x, d = 1) => (x === null || x === undefined ? 'n/a' : Number(x).toFixed(d));
const frames = (m) => `${f(m.p50)} / ${f(m.p95)} / ${f(m.max)}`;
const out = [
  '| Profile | Library | Style | Pan p50 / p95 / max frame (ms) | Pan dropped | Pan updates/s | Pan shift (h) | Zoom p50 / p95 / max (ms) | Zoom dropped | Zoom updates/s | Span after zoom (h) | Tooltip median / p95 (ms) | Tap INP median / max (ms) | Added gzip (KB) |',
  '| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |',
];
for (const [key, r] of Object.entries(results.data)) {
  const [profile, lib, style] = key.split('/');
  const p = r.pan.median;
  const z = r.zoom.median;
  out.push(
    `| ${profile} | ${lib} | ${style} | ${frames(p)} | ${f(p.dropped, 0)} | ${f(p.windowUpdatesPerSec, 0)} | ${f(p.panShiftH, 2)} | ${frames(z)} | ${f(z.dropped, 0)} | ${f(z.windowUpdatesPerSec, 0)} | ${f(z.spanAfterH, 2)} | ${f(r.tooltip.median)} / ${f(r.tooltip.p95)} (${String(r.tooltip.shown)}/${String(r.tooltip.samples)}) | ${profile === 'phone' ? `${f(r.tooltip.tapInpMedian, 0)} / ${f(r.tooltip.tapInpMax, 0)} (${String(r.tooltip.tapInteractions)} ≥ 16 ms)` : 'not measured'} | ${f(results.sizes[lib].gzip / 1024)} |`,
  );
}
out.push(
  '',
  '| Profile | Library | Style | Slider move p50 / p95 / max (ms) | Move dropped | Move updates/s | Move shift (h) / expected | Grip p50 / p95 / max (ms) | Grip dropped | Grip updates/s | Grip shift (h) | Window as expected (all runs) |',
  '| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |',
);
for (const [key, r] of Object.entries(results.data)) {
  if (!r.sliderMove) continue;
  const [profile, lib, style] = key.split('/');
  const m = r.sliderMove.median;
  const g = r.sliderGrip.median;
  out.push(
    `| ${profile} | ${lib} | ${style} | ${frames(m)} | ${f(m.dropped, 0)} | ${f(m.windowUpdatesPerSec, 0)} | ${f(m.panShiftH)} / ${f(r.sliderMove.expectShiftH)} | ${frames(g)} | ${f(g.dropped, 0)} | ${f(g.windowUpdatesPerSec, 0)} | ${f(g.panShiftH)} | ${String(r.sliderMove.allOk && r.sliderGrip.allOk)} |`,
  );
}
console.log(out.join('\n'));
for (const [key, r] of Object.entries(results.data))
  console.log(
    key,
    'max input lag (ms):',
    Object.entries(r)
      .filter(([k]) => k !== 'tooltip')
      .map(([k, v]) => `${k} ${f(v.maxInputLagMs)}`)
      .join(', '),
    '| page scrolled/zoomed:',
    Object.values(r).some((v) => v.pageMoved),
    '| tooltip still visible before a sample:',
    r.tooltip.stillVisible,
  );
console.log('\nCSP check:', JSON.stringify(results.cspCheck));
console.log(
  'All runs changed the window:',
  Object.values(results.data).every((r) =>
    Object.entries(r).every(([k, v]) => k === 'tooltip' || v.allChanged),
  ),
);
await browser.close();
server.close();
