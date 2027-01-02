// Values vitest.config.ts passes to every test with `test.provide`, read with `inject()` from 'vitest'.
declare module 'vitest' {
  export interface ProvidedContext {
    /** Whether `screenshot()` saves pictures: on only in `mise run screenshots:web` (T1SCOUT_SCREENSHOTS=1). */
    screenshots: boolean;
  }
}

export {};
