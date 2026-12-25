// Browser commands for specs: they run in the test runner (Node) with the Playwright page, for what a page
// cannot do to itself. Registered in vitest.config.ts; called with `commands.<name>()` from 'vitest/browser'.
import type { BrowserCommand } from 'vitest/node';

export interface MediaFeatures {
  reducedMotion?: 'reduce' | 'no-preference' | null;
  forcedColors?: 'active' | 'none' | null;
}

/**
 * Emulates user preferences (`prefers-reduced-motion`, `forced-colors`) for the page; `null` restores the
 * browser's own value. Specs reset it with `onTestFinished`.
 */
export const emulateMedia: BrowserCommand<[features: MediaFeatures]> = async (
  context,
  features,
) => {
  if (context.provider.name !== 'playwright') {
    throw new Error(`emulateMedia needs the Playwright provider, not ${context.provider.name}`);
  }
  await context.page.emulateMedia(features);
};

declare module 'vitest/browser' {
  interface BrowserCommands {
    emulateMedia: (features: MediaFeatures) => Promise<void>;
  }
}
