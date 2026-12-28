// Reads the theme CSS for Vite config load. Node-only (no @types/node in web/): typed by read-styles.d.ts.
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

/** Theme stylesheet used for manifest colours and the theme-color pair. */
export function readStyles() {
  return readFileSync(fileURLToPath(new URL('../src/styles.css', import.meta.url)), 'utf8');
}
