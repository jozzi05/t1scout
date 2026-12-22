import { playwright } from '@vitest/browser-playwright';
import { configDefaults, defineConfig, mergeConfig } from 'vitest/config';

import { baseConfig } from './vite.base.ts';

// Every test runs in two browser setups: desktop in the light theme and a narrow phone (320×640, the
// narrowest width for WCAG 1.4.10 reflow) in the dark theme.
// Screenshots from `screenshot()` (src/test/render.tsx) go to test-results/screenshots/<setup>/ and those of
// failed tests to test-results/attachments/. They are for reviewing a change and debugging a failed run:
// not committed and never compared.
const instances = [
  { name: 'desktop-light', viewport: { width: 1280, height: 800 }, colorScheme: 'light' },
  { name: 'phone-dark', viewport: { width: 320, height: 640 }, colorScheme: 'dark' },
] as const;

export default mergeConfig(
  baseConfig,
  defineConfig({
    test: {
      include: ['src/**/*.test.{ts,tsx}'],
      exclude: [...configDefaults.exclude, 'src/lint-fixtures/**'],
      setupFiles: ['src/test/setup.ts'],
      // Failure screenshots and other attachments, next to the review screenshots (not committed).
      attachmentsDir: 'test-results/attachments',
      browser: {
        enabled: true,
        headless: true,
        commands: {
          async setForcedColors(ctx, forcedColors: 'active' | 'none') {
            if (ctx.provider.name !== 'playwright') {
              throw new Error(
                `setForcedColors requires the Playwright browser provider (got "${ctx.provider.name}")`,
              );
            }
            await ctx.page.emulateMedia({ forcedColors });
          },
        },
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
