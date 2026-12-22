#!/usr/bin/env node
// Compatibility harness CLI. Usage: see compat/README.md.
import { mkdirSync, readFileSync, writeFileSync, existsSync, statSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { createHash } from 'node:crypto';
import { loadCases } from './lib/cases.mjs';
import { createClient, runCase, runRealtimeCase } from './lib/runner.mjs';
import { assertRecordable, diff, report } from './lib/compare.mjs';
import { generate } from './lib/generate.mjs';
import { outcome, outcomeFailed } from './lib/outcome.mjs';
import { DATASET_SEED, generateDataset } from './lib/dataset.mjs';
import { COMPOSE_NIGHTSCOUT_URL, loadAndVerifyHttp } from './lib/load-dataset.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const USAGE = `usage:
  compat.mjs record <base-url> [--out <dir>] [--filter <id-prefix>]
  compat.mjs compare <left> <right> [--filter <id-prefix>] [--target t1scout]   (each side: base URL or recordings dir)
  compat.mjs generate [--seed <n>] [--readings <n>]
  with --target t1scout, <left> is a recordings directory and <right> is the t1scout base URL
  compat.mjs dataset [--seed <n>]
  compat.mjs dataset-load [--seed <n>]   (HTTP verify; needs the compose network)
env: COMPAT_API_SECRET  API secret of the targets (sent as SHA-1 in the api-secret header)
     COMPAT_CASES       directory of case files (default compat/cases)`;

const { values: opts, positionals: [command, ...args] } = parseArgs({
  allowPositionals: true,
  options: {
    out: { type: 'string', default: join(here, 'recorded', 'nightscout-15.0.9') },
    filter: { type: 'string', default: '' },
    seed: { type: 'string' },
    readings: { type: 'string', default: '288' },
    target: { type: 'string' },
  },
});

const isUrl = (s) => /^https?:\/\//.test(s);

function isDirectory(path) {
  try {
    return statSync(path).isDirectory();
  } catch {
    return false;
  }
}

/** Returns a function id → {response, problems} for a URL target or a recordings directory. */
function source(target) {
  const secret = process.env.COMPAT_API_SECRET;
  const secrets = secret ? [secret, createHash('sha1').update(secret).digest('hex')] : [];
  const request = isUrl(target) ? createClient(target, secret) : null;
  if (!request && !existsSync(target)) throw new Error(`${target}: not a URL and no such directory`);
  return async (c) => {
    let result;
    if (request) {
      result = c.socket ? await runRealtimeCase(request, c, target) : await runCase(request, c);
    } else {
      const file = join(target, `${c.id}.json`);
      if (!existsSync(file)) throw new Error(`no recording ${file}`);
      result = { response: JSON.parse(readFileSync(file, 'utf8')), problems: [] };
    }
    assertRecordable(result.response, secrets);
    return result;
  };
}

async function main() {
  const cases = () => loadCases(process.env.COMPAT_CASES || join(here, 'cases'), opts.filter);
  if (opts.target && opts.target !== 't1scout') {
    console.error(USAGE);
    return 2;
  }
  if (opts.target && command !== 'compare') {
    console.error(USAGE);
    return 2;
  }
  const seed = opts.seed !== undefined ? Number(opts.seed) : undefined;
  if (command === 'generate') {
    console.log(JSON.stringify(generate({ seed: seed ?? 1, readings: Number(opts.readings) }), null, 2));
  } else if (command === 'dataset') {
    console.log(JSON.stringify(generateDataset({ seed: seed ?? DATASET_SEED }), null, 2));
  } else if (command === 'dataset-load') {
    await loadAndVerifyHttp({
      baseUrl: args[0] ?? COMPOSE_NIGHTSCOUT_URL,
      secret: process.env.COMPAT_API_SECRET,
      seed: seed ?? DATASET_SEED,
    });
  } else if (command === 'record' && args.length === 1) {
    const run = source(args[0]);
    mkdirSync(opts.out, { recursive: true });
    let failed = 0;
    for (const c of cases()) {
      const { response, problems } = await run(c);
      writeFileSync(join(opts.out, `${c.id}.json`), `${JSON.stringify(response, null, 2)}\n`);
      console.log(`${problems.length ? 'FAIL ' : 'rec  '} ${c.id}${problems.length ? `: ${problems.join('; ')}` : ''}`);
      failed += problems.length ? 1 : 0;
    }
    return failed ? 1 : 0;
  } else if (command === 'compare' && args.length === 2) {
    const t1scout = opts.target === 't1scout';
    if (t1scout && (!isDirectory(args[0]) || !isUrl(args[1]))) {
      console.error(USAGE);
      return 2;
    }
    const [left, right] = args.map(source);
    const results = [];
    for (const c of cases()) {
      try {
        const [l, r] = [await left(c), await right(c)];
        const differences = [...l.problems, ...r.problems, ...diff(l.response, r.response)];
        const row = { id: c.id, differences };
        if (t1scout) row.outcome = outcome(c.t1scout, { differences, status: r.response.status });
        results.push(row);
      } catch (e) {
        const row = { id: c.id, differences: [], error: e.message };
        if (t1scout) row.outcome = outcome(c.t1scout, { error: e.message, differences: [] });
        results.push(row);
      }
    }
    console.log(report(results, args[0], args[1]));
    if (t1scout) return results.some((r) => outcomeFailed(r.outcome)) ? 1 : 0;
    return results.some((r) => r.error || r.differences.length) ? 1 : 0;
  } else {
    console.error(USAGE);
    return 2;
  }
  return 0;
}

process.exitCode = await main();
