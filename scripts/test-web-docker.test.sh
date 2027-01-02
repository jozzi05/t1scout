#!/usr/bin/env bash
# Tests for test-web-docker.sh (volume_name() and the --screenshots switch) and the screenshots:web task.
# Run: mise run test:tooling. Does not require Docker: `docker` and `mise` are stubbed.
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

# main() with docker and mise stubbed: records the container environment and the arguments given to vitest
# (everything after the inline script and its `bash` $0).
docker() {
  local arg
  docker_env=()
  vitest_args=()
  while (($#)); do
    arg="$1"
    shift
    case "$arg" in
      -e) docker_env+=("$1") && shift ;;
      -c) shift 2 && vitest_args=("$@") && return 0 ;;
    esac
  done
}
mise() { echo 0.0.0; }

main src/x.test.tsx
assert_eq "without --screenshots, screenshots are off" "$(printf '%s\n' "${docker_env[@]}" | grep '^T1SCOUT_SCREENSHOTS=')" "T1SCOUT_SCREENSHOTS=0"
assert_eq "without --screenshots, the args reach vitest unchanged" "${vitest_args[*]}" "src/x.test.tsx"

main --screenshots src/x.test.tsx src/y.test.tsx
assert_eq "--screenshots turns screenshots on" "$(printf '%s\n' "${docker_env[@]}" | grep '^T1SCOUT_SCREENSHOTS=')" "T1SCOUT_SCREENSHOTS=1"
assert_eq "--screenshots is not passed to vitest, the specs are" "${vitest_args[*]}" "src/x.test.tsx src/y.test.tsx"

main --screenshots
assert_eq "--screenshots without specs runs all specs" "${#vitest_args[@]}" "0"

unset -f mise
task_run=$(cd "$here/.." && mise tasks info screenshots:web --json | node -p 'JSON.parse(require("fs").readFileSync(0, "utf8")).run.join("\n")')
assert_eq "mise run screenshots:web runs this script with --screenshots" "$task_run" "scripts/test-web-docker.sh --screenshots"

exit "$fail"
