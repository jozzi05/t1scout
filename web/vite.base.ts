import tailwindcss from '@tailwindcss/vite';
import react from '@vitejs/plugin-react';
import { defineConfig } from 'vite';

import { pwa } from './pwa/plugin.ts';

/** Shared Vite configuration for dev, production builds and Vitest (which adds no dev proxy). */
export const baseConfig = defineConfig({
  plugins: [react(), tailwindcss(), pwa()],
  build: {
    // The server embeds dist/ and caches everything under assets/ as immutable (crates/t1scout/src/ui.rs),
    // so only content-hashed files may go there: web/public/assets/ is reserved (docs/process/ui.md).
    assetsDir: 'assets',
    // Source maps are not shipped in the binary.
    sourcemap: false,
    // No data: URLs: the Content Security Policy allows images and fonts from 'self' only.
    assetsInlineLimit: 0,
    // bundle-size.js reads dist/.vite/manifest.json to classify initial and lazy chunks. The file is
    // neither served by the binary nor precached by the service worker.
    manifest: true,
  },
});
