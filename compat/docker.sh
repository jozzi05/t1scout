#!/usr/bin/env sh
# Start the pinned Nightscout, run the harness CLI against it inside the internal network, tear everything down.
# `check` also builds t1scout from this tree and compares every case with the same recordings.
# Usage: compat/docker.sh check
#        compat/docker.sh <compat.mjs arguments>   e.g. compat/docker.sh compare recorded/nightscout-15.0.9 http://nightscout:1337
set -eu
cd "$(dirname "$0")"

# Throwaway t1scout keys for this run, exported for Compose interpolation. Before the trap and for every
# subcommand: Compose interpolates the whole file for any command, `down` included. Never echoed (no `set -x`).
key() { od -An -tx1 -N32 /dev/urandom | tr -d ' \n'; }
T1SCOUT_PEPPER=$(key)
T1SCOUT_ENCRYPTION_KEY=$(key)
T1SCOUT_JWT_KEY=$(key)
for value in "$T1SCOUT_PEPPER" "$T1SCOUT_ENCRYPTION_KEY" "$T1SCOUT_JWT_KEY"; do
  [ "${#value}" -eq 64 ] || { echo "error: cannot generate the t1scout keys" >&2; exit 1; }
done
export T1SCOUT_PEPPER T1SCOUT_ENCRYPTION_KEY T1SCOUT_JWT_KEY

compose() { docker compose -f compose.yaml "$@"; }
trap 'compose --profile runner down --volumes --remove-orphans >/dev/null 2>&1' EXIT INT TERM

# After the API compare: insert the generated dataset, restart Nightscout so the auth cache loads, then verify.
load_generated_dataset() {
  command -v node >/dev/null
  node --input-type=module -e '
import { generateDataset } from "./lib/dataset.mjs";
import { assertComposeMongoTarget, buildLoadScript, COMPOSE_MONGO_URL } from "./lib/load-dataset.mjs";
assertComposeMongoTarget(COMPOSE_MONGO_URL);
process.stdout.write(buildLoadScript(generateDataset({ seed: 202 })));
' | compose exec -T mongo mongosh --quiet nightscout
  compose restart nightscout
  compose up --detach --wait --quiet-pull nightscout
  node --input-type=module -e '
import { generateDataset } from "./lib/dataset.mjs";
import { assertComposeMongoTarget, buildMongoVerifyScript, COMPOSE_MONGO_URL } from "./lib/load-dataset.mjs";
assertComposeMongoTarget(COMPOSE_MONGO_URL);
process.stdout.write(buildMongoVerifyScript(generateDataset({ seed: 202 })));
' | compose exec -T mongo mongosh --quiet nightscout
  compose run --rm --user "$(id -u):$(id -g)" runner dataset-load --seed 202
}

log_t1scout() { compose logs t1scout >&2 || true; }

# Fails without printing the logs, which would print the key with them.
assert_no_keys_in_logs() {
  logs=$(compose logs --no-color t1scout | tr '[:upper:]' '[:lower:]')
  for value in "$T1SCOUT_PEPPER" "$T1SCOUT_ENCRYPTION_KEY" "$T1SCOUT_JWT_KEY"; do
    case $logs in
      *"$value"*)
        echo "error: a t1scout key appears in compose logs" >&2
        exit 1
        ;;
    esac
  done
}

wait_t1scout() {
  compose run --rm --no-deps --entrypoint node runner -e '
    (async () => {
      for (let i = 0; i < 60; i++) {
        try {
          const r = await fetch("http://t1scout:1337/healthz");
          if (r.ok) process.exit(0);
        } catch (e) {}
        await new Promise((resolve) => setTimeout(resolve, 1000));
      }
      process.exit(1);
    })();
  '
}

run_compare() {
  compose run --rm --user "$(id -u):$(id -g)" runner "$@"
}

if [ "${1:-}" = check ]; then
  if ! compose build t1scout; then
    log_t1scout
    exit 1
  fi
  if ! compose up --detach --wait --quiet-pull mongo nightscout t1scout; then
    log_t1scout
    exit 1
  fi
  if ! wait_t1scout; then
    echo "t1scout did not answer GET /healthz" >&2
    log_t1scout
    exit 1
  fi
  ns=0
  t1=0
  run_compare compare recorded/nightscout-15.0.9 http://nightscout:1337 || ns=1
  run_compare compare --target t1scout recorded/nightscout-15.0.9 http://t1scout:1337 || t1=1
  if [ "$ns" -ne 0 ] || [ "$t1" -ne 0 ]; then
    log_t1scout
    exit 1
  fi
  load_generated_dataset
  assert_no_keys_in_logs
  exit 0
fi

compose up --detach --wait --quiet-pull mongo nightscout
run_compare "$@"
if [ "${1:-}" = compare ]; then
  load_generated_dataset
fi
