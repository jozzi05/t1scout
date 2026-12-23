// Starts and stops the release binary (`mise run build`) for the end-to-end tests in this folder, on a free
// local port with a throwaway data directory and throwaway keys.
import { spawn } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { existsSync } from 'node:fs';
import { mkdir, mkdtemp, rm } from 'node:fs/promises';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const BINARY = fileURLToPath(new URL('../../target/release/t1scout', import.meta.url));
const HOST = '127.0.0.1';
const STARTUP_TIMEOUT_MS = 15_000;
const SHUTDOWN_TIMEOUT_MS = 5_000;

/** A port that is free right now (the server binds it a moment later). */
function freePort() {
  return new Promise((resolve, reject) => {
    const probe = createServer();
    probe.once('error', reject);
    probe.listen(0, HOST, () => {
      const { port } = probe.address();
      probe.close(() => resolve(port));
    });
  });
}

/**
 * Starts the release binary and waits for `/healthz`. Returns `{ baseUrl, log(), kill(), stop(), restart() }`;
 * `kill()` sends SIGTERM, then SIGKILL after SHUTDOWN_TIMEOUT_MS, keeping the port/data directory/keys.
 * `stop()` calls `kill()` and removes the data directory.
 * `restart()` calls `kill()` if running, keeps the same port/data directory/keys, and starts again.
 */
export async function startServer() {
  if (!existsSync(BINARY)) {
    throw new Error(`release binary not found at ${BINARY}: run \`mise run build\` first`);
  }
  const dataDir = await mkdtemp(join(tmpdir(), 't1scout-e2e-'));
  const port = await freePort();
  const baseUrl = `http://${HOST}:${port}`;
  // Throwaway keys for this run only.
  const keys = {
    T1SCOUT_PEPPER: randomBytes(32).toString('hex'),
    T1SCOUT_ENCRYPTION_KEY: randomBytes(32).toString('hex'),
    T1SCOUT_JWT_KEY: randomBytes(32).toString('hex'),
  };
  let serverLog = '';
  let server = null;

  async function stopProcess() {
    const current = server;
    server = null;
    if (!current || current.exitCode !== null || current.signalCode !== null) {
      return;
    }
    const exited = new Promise((resolve) => current.once('exit', resolve));
    current.kill('SIGTERM');
    let timer;
    const timedOut = new Promise((resolve) => {
      timer = setTimeout(() => resolve('timeout'), SHUTDOWN_TIMEOUT_MS);
    });
    const result = await Promise.race([exited, timedOut]);
    clearTimeout(timer);
    if (result === 'timeout') {
      current.kill('SIGKILL');
      await exited;
    }
  }

  async function launch() {
    await mkdir(dataDir, { recursive: true });
    const child = spawn(BINARY, [], {
      env: {
        PATH: process.env.PATH,
        RUST_LOG: 'warn',
        T1SCOUT_BIND_ADDRESS: HOST,
        T1SCOUT_PORT: String(port),
        T1SCOUT_DATA_DIR: dataDir,
        ...keys,
      },
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    server = child;
    child.once('error', (error) => (serverLog += `${error}\n`));
    child.stdout.on('data', (chunk) => (serverLog += chunk));
    child.stderr.on('data', (chunk) => (serverLog += chunk));

    const deadline = Date.now() + STARTUP_TIMEOUT_MS;
    for (;;) {
      if (child.exitCode !== null) {
        throw new Error(`t1scout exited with code ${child.exitCode}:\n${serverLog}`);
      }
      try {
        const response = await fetch(`${baseUrl}/healthz`);
        if (response.ok) break;
      } catch {
        // Not listening yet.
      }
      if (Date.now() > deadline) {
        throw new Error(
          `t1scout did not answer /healthz within ${STARTUP_TIMEOUT_MS} ms:\n${serverLog}`,
        );
      }
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
  }

  async function stop() {
    await stopProcess();
    await rm(dataDir, { recursive: true, force: true });
  }

  async function restart() {
    await stopProcess();
    await launch();
  }

  try {
    await launch();
  } catch (error) {
    await stop();
    throw error;
  }

  return { baseUrl, log: () => serverLog, kill: stopProcess, stop, restart };
}
