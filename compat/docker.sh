#!/usr/bin/env sh
# Start the pinned Nightscout, run the harness CLI against it inside the internal network, tear everything down.
# Usage: compat/docker.sh <compat.mjs arguments>   e.g. compat/docker.sh compare recorded/nightscout-15.0.9 http://nightscout:1337
set -eu
cd "$(dirname "$0")"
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

compose up --detach --wait --quiet-pull mongo nightscout
compose run --rm --user "$(id -u):$(id -g)" runner "$@"
if [ "${1:-}" = compare ]; then
  load_generated_dataset
fi
