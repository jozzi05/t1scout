declare module 'vitest/browser' {
  interface BrowserCommands {
    setForcedColors: (forcedColors: 'active' | 'none') => Promise<void>;
  }
}

export {};
