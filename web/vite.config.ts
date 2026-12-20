import tailwindcss from '@tailwindcss/vite';
import react from '@vitejs/plugin-react';
import { playwright } from '@vitest/browser-playwright';
import { loadEnv, type ProxyOptions } from 'vite';
import { defineConfig } from 'vitest/config';

// Every test runs in two browser setups: desktop in the light theme and a narrow phone (320×640, the
// narrowest width for WCAG 1.4.10 reflow) in the dark theme.
// Screenshots from `screenshot()` (src/test/render.tsx) go to test-results/screenshots/<setup>/ and those of
// failed tests to test-results/attachments/. They are for reviewing a change and debugging a failed run:
// not committed and never compared.
const instances = [
  { name: 'desktop-light', viewport: { width: 1280, height: 800 }, colorScheme: 'light' },
  { name: 'phone-dark', viewport: { width: 320, height: 640 }, colorScheme: 'dark' },
] as const;

// The Rust server in development (`mise run dev:server`): DEFAULT_PORT in crates/t1scout/src/config.rs.
const DEFAULT_DEV_API = 'http://127.0.0.1:1337';

/** Server route prefixes, anchored so `/apiary` or `/pebbles` stay client routes; a query may follow. */
const SERVER_ROUTES = ['^/api(?:[/?]|$)', '^/healthz(?:[/?]|$)', '^/pebble(?:[/?]|$)'];
const SOCKET_IO_ROUTE = '^/socket\\.io(?:[/?]|$)';

/**
 * Dev server only: forward server routes to the Rust server. Never in Vitest (mode `test` or VITEST set),
 * so specs can't reach a local server holding real health data; they use the mocked API client.
 * T1SCOUT_DEV_API overrides the target; it is read from the process environment only (no .env files) and
 * never exposed to the app (not a VITE_ variable). Empty means the default.
 */
function devProxy(mode: string): Record<string, ProxyOptions> {
  const override = loadEnv(mode, false, 'T1SCOUT_DEV_')['T1SCOUT_DEV_API'];
  const target = override || DEFAULT_DEV_API;
  const { protocol } = new URL(target);
  if (protocol !== 'http:' && protocol !== 'https:') {
    throw new Error(`T1SCOUT_DEV_API must be an http(s) URL, got ${target}`);
  }
  return {
    ...Object.fromEntries(SERVER_ROUTES.map((route) => [route, { target }])),
    [SOCKET_IO_ROUTE]: { target, ws: true },
  };
}

export default defineConfig(({ command, mode }) => {
  const inVitest = Boolean(loadEnv(mode, false, 'VITEST')['VITEST']);
  const proxy = command === 'serve' && mode !== 'test' && !inVitest ? devProxy(mode) : undefined;

  return {
    plugins: [react(), tailwindcss()],
    build: {
      // The server embeds dist/ and caches everything under assets/ as immutable (crates/t1scout/src/ui.rs),
      // so only content-hashed files may go there: web/public/assets/ is reserved (docs/process/ui.md).
      assetsDir: 'assets',
      // Source maps are not shipped in the binary.
      sourcemap: false,
      // No data: URLs: the Content Security Policy allows images and fonts from 'self' only.
      assetsInlineLimit: 0,
    },
    server: proxy ? { proxy } : {},
    test: {
      include: ['src/**/*.test.{ts,tsx}'],
      setupFiles: ['src/test/setup.ts'],
      // Failure screenshots and other attachments, next to the review screenshots (not committed).
      attachmentsDir: 'test-results/attachments',
      browser: {
        enabled: true,
        headless: true,
        instances: instances.map(({ name, viewport, colorScheme }) => ({
          browser: 'chromium',
          name,
          viewport,
          provider: playwright({ contextOptions: { colorScheme } }),
          screenshotDirectory: `test-results/screenshots/${name}`,
        })),
      },
    },
  };
});
