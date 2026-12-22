#!/usr/bin/env sh
# Start the pinned Nightscout, run the harness CLI against it inside the internal network, tear everything down.
# `check` also builds t1scout from this tree and compares every case with the same recordings.
# Usage: compat/docker.sh check
#        compat/docker.sh <compat.mjs arguments>   e.g. compat/docker.sh compare recorded/nightscout-15.0.9 http://nightscout:1337
set -eu
cd "$(dirname "$0")"
compose() { docker compose -f compose.yaml "$@"; }
trap 'compose --profile runner down --volumes --remove-orphans >/dev/null 2>&1' EXIT INT TERM

log_t1scout() { compose logs t1scout >&2 || true; }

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
  exit 0
fi

compose up --detach --wait --quiet-pull mongo nightscout
run_compare "$@"
