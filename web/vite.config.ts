import { defineConfig, mergeConfig, type ProxyOptions } from 'vite';

import { baseConfig } from './vite.base.ts';

// Minimal declaration for Node's `process.env`: web/ is typed for the browser (`tsconfig` types:
// `vite/client`), and config files only need `process.env`, so no `@types/node` dependency is added.
declare const process: { env: Record<string, string | undefined> };

// The Rust server in development (`mise run dev:server`): DEFAULT_PORT in crates/t1scout/src/config.rs.
const DEFAULT_DEV_API = 'http://127.0.0.1:1337';

/** Server route prefixes, anchored so `/apiary` or `/pebbles` stay client routes; a query may follow. */
const SERVER_ROUTES = ['^/api(?:[/?]|$)', '^/healthz(?:[/?]|$)', '^/pebble(?:[/?]|$)'];
const SOCKET_IO_ROUTE = '^/socket\\.io(?:[/?]|$)';

/**
 * Dev server only: forward server routes to the Rust server. Vitest uses `vitest.config.ts`, which has no
 * proxy, so specs can't reach a local server holding real health data; they use the mocked API client.
 * T1SCOUT_DEV_API overrides the target; it is read from the process environment only (no .env files) and
 * never exposed to the app (not a VITE_ variable). Empty means the default.
 */
function devProxy(): Record<string, ProxyOptions> {
  const override = process.env.T1SCOUT_DEV_API;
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

export default defineConfig(({ command }) =>
  command === 'serve' ? mergeConfig(baseConfig, { server: { proxy: devProxy() } }) : baseConfig,
);
