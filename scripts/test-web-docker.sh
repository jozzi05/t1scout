#!/usr/bin/env bash
# Runs the web tests (`mise run test:web`'s steps) inside the pinned Playwright image that CI uses, so
# rendering and screenshots match CI and no browser libraries are needed on the host.
#
# Usage: scripts/test-web-docker.sh [--screenshots] [vitest args...]
#   (normally via `mise run test:web:docker`, or `mise run screenshots:web [spec...]` for --screenshots)
#
# --screenshots turns `screenshot()` on (T1SCOUT_SCREENSHOTS=1): it clears web/test-results/screenshots/, skips
# the Node config tests and runs only the given specs (all when none), saving their pictures for a pull request.
# Without it screenshots stay off, as in CI.
#
# The repo is mounted read-write; web/node_modules is a per-checkout Docker volume instead, so the container's
# Linux install never mixes with the host's (e.g. macOS) one or with another worktree's install. Screenshots
# and failure pictures land in web/test-results/ as on the host.
#
# Cleanup old per-checkout volumes:
#   docker volume ls -q -f name=t1scout-web-node-modules- | xargs -r docker volume rm
# Remove the old shared volume (if present from before per-checkout naming):
#   docker volume rm t1scout-web-node-modules
set -euo pipefail

# Keep equal to the `playwright` version in web/pnpm-lock.yaml and the `web` job's container in
# .github/workflows/ci.yml (web/playwright-image.test.js checks this).
image=mcr.microsoft.com/playwright:v1.66.1-noble@sha256:6e51ecafc37cbc4a35e851b5610767561f89e7f0de7d2e91032b74a24f854199

volume_name() {
  local path="$1" base sum
  base=$(basename "$path" | tr -c 'a-zA-Z0-9_.-' '-' | sed 's/^-*//;s/-*$//')
  if [[ -z "$base" ]]; then
    base=repo
  fi
  sum=$(printf '%s' "$path" | cksum | awk '{print $1}')
  printf 't1scout-web-node-modules-%s-%s\n' "$base" "$sum"
}

main() {
  local repo pnpm_version node_modules_volume screenshots=0
  if [[ "${1:-}" == --screenshots ]]; then
    screenshots=1
    shift
  fi
  repo=$(cd "$(dirname "$0")/.." && pwd)
  pnpm_version=$(cd "$repo" && mise current pnpm)
  node_modules_volume=$(volume_name "$repo")

  docker run --rm --init \
    -e CI \
    -e T1SCOUT_SCREENSHOTS="$screenshots" \
    -e PNPM_VERSION="$pnpm_version" \
    -e HOST_UID="$(id -u)" \
    -e HOST_GID="$(id -g)" \
    -v "$repo":/repo \
    -v "$node_modules_volume":/repo/web/node_modules \
    -v t1scout-web-cache:/root/.cache \
    -w /repo/web \
    "$image" \
    bash -euo pipefail -c '
      # Hand the pictures back to the host user even when a test fails.
      trap "mkdir -p test-results && chown -R \"\$HOST_UID:\$HOST_GID\" test-results" EXIT
      pnpm() { npx --yes --cache /root/.cache/npm "pnpm@$PNPM_VERSION" "$@"; }
      pnpm install --frozen-lockfile --store-dir /root/.cache/pnpm-store
      if [[ "$T1SCOUT_SCREENSHOTS" == 1 ]]; then
        rm -rf test-results/screenshots
      else
        node --test "*.test.js" "pwa/*.test.js"
      fi
      pnpm exec vitest run "$@"
    ' bash "$@"
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  main "$@"
fi
