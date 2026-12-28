import tailwindcss from '@tailwindcss/vite';
import react from '@vitejs/plugin-react';
import { defineConfig } from 'vite';
import { VitePWA } from 'vite-plugin-pwa';

import { MANIFEST_FILE, pwa, webManifest } from './pwa/plugin.ts';
import { readStyles } from './pwa/read-styles.js';

const css = readStyles();

/** Shared Vite configuration for dev, production builds and Vitest (which adds no dev proxy). */
export const baseConfig = defineConfig({
  plugins: [
    react(),
    tailwindcss(),
    pwa(css),
    VitePWA({
      strategies: 'injectManifest',
      srcDir: 'pwa',
      filename: 'sw.js',
      injectRegister: false,
      manifest: webManifest(css),
      manifestFilename: MANIFEST_FILE,
      minify: false,
      includeManifestIcons: false,
      devOptions: { enabled: false },
      injectManifest: {
        globPatterns: ['**/*'],
        globIgnores: [`**/${MANIFEST_FILE}`],
        injectionPoint: 'self.__WB_MANIFEST',
        rollupFormat: 'iife',
        minify: false,
        sourcemap: false,
      },
    }),
  ],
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
