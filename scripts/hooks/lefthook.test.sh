#!/usr/bin/env bash
# Tests for lefthook.yml. Run: mise run test:tooling
set -euo pipefail

root=$(CDPATH='' cd -- "$(dirname "$0")/../.." && pwd)
yml="$root/lefthook.yml"
fail=0

pass() { echo "  ✓ $1"; }
fail_msg() {
  echo "  ✗ $1"
  fail=1
}

assert_ok() {
  local label="$1"
  shift
  if "$@"; then
    pass "$label"
  else
    fail_msg "$label"
  fi
}

assert_fail() {
  local label="$1"
  shift
  if "$@"; then
    fail_msg "$label: expected failure"
  else
    pass "$label"
  fi
}

echo "lefthook.yml"
assert_ok "lefthook.yml exists" test -f "$yml"
assert_ok "defines commit-msg" grep -q '^commit-msg:' "$yml"
assert_ok "commit-msg runs commitlint" grep -q 'commitlint --edit {1}' "$yml"
# CI blocks on verified secrets; locally TruffleHog only warns (scripts/hooks/secret-scan.sh). gitleaks is gone.
assert_fail "no gitleaks command" grep -qi 'gitleaks' "$yml"
assert_ok "defines pre-commit" grep -q "^pre-commit:" "$yml"
assert_ok "pre-commit runs the warn-only secret scan" grep -q "run: scripts/hooks/secret-scan.sh" "$yml"

if command -v lefthook >/dev/null 2>&1; then
  if (cd "$root" && lefthook validate); then
    pass "lefthook validate"
  else
    fail_msg "lefthook validate"
  fi
elif command -v mise >/dev/null 2>&1 && mise which lefthook >/dev/null 2>&1; then
  if (cd "$root" && mise exec -- lefthook validate); then
    pass "lefthook validate"
  else
    fail_msg "lefthook validate"
  fi
else
  echo "  · lefthook validate skipped (lefthook not available)"
fi

exit "$fail"
