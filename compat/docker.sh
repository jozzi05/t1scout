#!/usr/bin/env sh
# Start the pinned Nightscout, run the harness CLI against it inside the internal network, tear everything down.
# Usage: compat/docker.sh <compat.mjs arguments>   e.g. compat/docker.sh compare recorded/nightscout-15.0.9 http://nightscout:1337
set -eu
cd "$(dirname "$0")"
compose() { docker compose -f compose.yaml "$@"; }
trap 'compose --profile runner down --volumes --remove-orphans >/dev/null 2>&1' EXIT INT TERM
compose up --detach --wait --quiet-pull mongo nightscout
compose run --rm --user "$(id -u):$(id -g)" runner "$@"
