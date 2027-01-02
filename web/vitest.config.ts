import { playwright } from '@vitest/browser-playwright';
import { configDefaults, defineConfig, mergeConfig } from 'vitest/config';

import { baseConfig } from './vite.base.ts';
import { emulateMedia } from './src/test/commands.ts';

// Node's `process.env` without `@types/node`, as in vite.config.ts.
declare const process: { env: Record<string, string | undefined> };

// Every test runs in two browser setups: desktop in the light theme and a narrow phone (320×640, the
// narrowest width for WCAG 1.4.10 reflow) in the dark theme.
// `screenshot()` (src/test/render.tsx) saves pictures to test-results/screenshots/<setup>/ only when
// T1SCOUT_SCREENSHOTS=1 (`mise run screenshots:web [spec…]`), for showing a UI change in its pull request.
// Failed tests always save a picture to test-results/attachments/ for debugging. Not committed, never compared.
const instances = [
  { name: 'desktop-light', viewport: { width: 1280, height: 800 }, colorScheme: 'light' },
  { name: 'phone-dark', viewport: { width: 320, height: 640 }, colorScheme: 'dark' },
] as const;
const screenshots = process.env.T1SCOUT_SCREENSHOTS === '1';

export default mergeConfig(
  baseConfig,
  defineConfig({
    test: {
      include: ['src/**/*.test.{ts,tsx}'],
      exclude: [...configDefaults.exclude, 'src/lint-fixtures/**'],
      setupFiles: ['src/test/setup.ts'],
      provide: { screenshots },
      // Failure screenshots and other attachments (not committed).
      attachmentsDir: 'test-results/attachments',
      browser: {
        enabled: true,
        commands: { emulateMedia },
        headless: true,
        instances: instances.map(({ name, viewport, colorScheme }) => ({
          browser: 'chromium',
          name,
          viewport,
          // Clipboard access lets component objects paste like a user (`FieldObject.paste()`).
          provider: playwright({
            contextOptions: { colorScheme, permissions: ['clipboard-read', 'clipboard-write'] },
          }),
          screenshotDirectory: `test-results/screenshots/${name}`,
        })),
      },
    },
  }),
);
