// The interactive chart test page (#302 spike): a separate Vite page, not part of the app bundle.
import { defineConfig, mergeConfig } from 'vite';

import { baseConfig } from '../vite.base.ts';

// Equal to CONTENT_SECURITY_POLICY in crates/t1scout/src/ui.rs: `vite preview` serves the build under it.
// (The dev server doesn't: Vite dev injects inline styles and the React refresh preamble.)
export const CSP =
  "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self'; font-src 'self'; " +
  "connect-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

const root = new URL('.', import.meta.url).pathname;

export default mergeConfig(
  baseConfig,
  defineConfig({
    root,
    // Relative asset URLs, so the build also works from a sub-path (static hosting).
    base: './',
    build: {
      outDir: `${root}dist`,
      emptyOutDir: true,
      manifest: true,
      chunkSizeWarningLimit: 2000,
    },
    // Reachable over the LAN or an SSH port forward (synthetic data only).
    server: { host: true, port: 5180, strictPort: true },
    preview: {
      host: true,
      port: 5181,
      strictPort: true,
      headers: { 'Content-Security-Policy': CSP },
    },
  }),
);
