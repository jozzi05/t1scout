/** Types for sw-build.js, which the Vite plugin and Node tests import without a build step. */

export const SERVICE_WORKER_FILE: string;
export function collectPrecacheFiles(outDir: string): string[];
export function computePrecacheVersion(outDir: string, files: readonly string[]): string;
export function buildServiceWorkerScript(
  precache: readonly string[],
  version: string,
  sources?: { routesSource: string; swLogicSource: string },
): string;
export function emitServiceWorker(root: string, buildOutDir: string): void;
