#!/usr/bin/env bash
# Tests for volume_name() in test-web-docker.sh. Run: mise run test:tooling
# Does not require Docker.
set -euo pipefail
here=$(dirname "$0")
# shellcheck source=scripts/test-web-docker.sh
source "$here/test-web-docker.sh"

fail=0

assert_eq() {
  local label="$1" got="$2" want="$3"
  if [[ "$got" == "$want" ]]; then
    echo "  ✓ $label"
  else
    echo "  ✗ $label: got '$got', want '$want'"
    fail=1
  fi
}

assert_ne() {
  local label="$1" a="$2" b="$3"
  if [[ "$a" != "$b" ]]; then
    echo "  ✓ $label"
  else
    echo "  ✗ $label: expected different names, both '$a'"
    fail=1
  fi
}

assert_valid_name() {
  local label="$1" name="$2"
  if [[ "$name" =~ ^[a-zA-Z0-9][a-zA-Z0-9_.-]+$ ]]; then
    echo "  ✓ $label ($name)"
  else
    echo "  ✗ $label: invalid docker volume name '$name'"
    fail=1
  fi
}

same_a=$(volume_name "/tmp/t1scout-worktrees/feat-1")
same_b=$(volume_name "/tmp/t1scout-worktrees/feat-1")
other=$(volume_name "/tmp/t1scout-worktrees/feat-2")
spaced=$(volume_name "/tmp/my worktrees/t1scout copy")

assert_eq "same path produces same name" "$same_a" "$same_b"
assert_ne "different paths produce different names" "$same_a" "$other"
assert_valid_name "normal path produces valid docker volume name" "$same_a"
assert_valid_name "other path produces valid docker volume name" "$other"
assert_valid_name "path with spaces produces valid docker volume name" "$spaced"

exit "$fail"
