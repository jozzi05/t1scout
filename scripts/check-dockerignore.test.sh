#!/usr/bin/env bash
# Tests for check-dockerignore.sh. Run: mise run test:tooling
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/.." && pwd)
checker="$here/check-dockerignore.sh"
fixtures="$here/tests/dockerignore"

fail=0

expect() {
  local want="$1" label="$2" path="$3" got
  if "$checker" "$path" 2>/dev/null; then
    got=ok
  else
    got=reject
  fi
  if [[ "$got" == "$want" ]]; then
    echo "  ✓ $want: $label"
  else
    echo "  ✗ expected $want, got $got: $label ($path)"
    fail=1
  fi
}

expect ok     "repo .dockerignore"        "$repo/.dockerignore"
expect ok     "good allowlist fixture"    "$fixtures/good.dockerignore"
expect reject "missing leading '*'"       "$fixtures/bad-no-star.dockerignore"
expect reject "missing **/.env*"          "$fixtures/bad-missing-env.dockerignore"
expect reject "missing **/*.key"          "$fixtures/bad-missing-key.dockerignore"
expect reject "missing **/*.sqlite*"      "$fixtures/bad-missing-sqlite.dockerignore"
expect reject "exclusion before '!'"      "$fixtures/bad-order.dockerignore"

exit "$fail"
