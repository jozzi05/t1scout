#!/usr/bin/env bash
# Tests for scripts/hooks/pre-push-scan.sh and lefthook.yml. Run: mise run test:tooling
set -euo pipefail

root=$(CDPATH='' cd -- "$(dirname "$0")/../.." && pwd)
script="$root/scripts/hooks/pre-push-scan.sh"
fail=0

pass() { echo "  ✓ $1"; }
fail_msg() {
  echo "  ✗ $1"
  fail=1
}

assert_eq() {
  local label="$1" got="$2" want="$3"
  if [[ "$got" == "$want" ]]; then
    pass "$label"
  else
    fail_msg "$label: got '$got', want '$want'"
  fi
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

# --- lefthook.yml defines the three hooks ---
yml="$root/lefthook.yml"
assert_ok "lefthook.yml exists" test -f "$yml"
assert_ok "lefthook.yml defines pre-commit" grep -q '^pre-commit:' "$yml"
assert_ok "lefthook.yml defines pre-push" grep -q '^pre-push:' "$yml"
assert_ok "lefthook.yml defines commit-msg" grep -q '^commit-msg:' "$yml"
assert_ok "pre-commit runs staged gitleaks" grep -q 'gitleaks git --pre-commit --staged' "$yml"
assert_ok "pre-push forwards stdin" grep -q 'use_stdin: true' "$yml"
assert_ok "commit-msg runs commitlint" grep -q 'commitlint --edit {1}' "$yml"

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

# --- pre-push range logic with a stub gitleaks ---
tmpdir=$(mktemp -d)
trap 'rm -rf "$tmpdir"' EXIT

stubdir="$tmpdir/bin"
mkdir -p "$stubdir"
log="$tmpdir/gitleaks.log"

cat >"$stubdir/gitleaks" <<'EOF'
#!/usr/bin/env sh
printf '%s\n' "$*" >>"$GITLEAKS_LOG"
exit 0
EOF
chmod +x "$stubdir/gitleaks"

# mise stub: `mise exec -- cmd...` runs cmd so the stub gitleaks on PATH is used.
cat >"$stubdir/mise" <<'EOF'
#!/usr/bin/env sh
if [ "$1" = "exec" ]; then
  shift
  while [ $# -gt 0 ] && [ "$1" != "--" ]; do
    shift
  done
  [ "${1:-}" = "--" ] && shift
  exec "$@"
fi
echo "unexpected mise invocation: $*" >&2
exit 1
EOF
chmod +x "$stubdir/mise"

zero=0000000000000000000000000000000000000000
local_sha=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
remote_sha=bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb

run_scan() {
  : >"$log"
  GITLEAKS_LOG="$log" PATH="$stubdir:/usr/bin:/bin" HOME="$tmpdir" MISE="$stubdir/mise" \
    "$script"
}

# Existing branch: remote..local
printf 'refs/heads/feat %s refs/heads/feat %s\n' "$local_sha" "$remote_sha" | run_scan
assert_eq "existing branch scans remote..local" "$(cat "$log")" \
  "git --log-opts=$remote_sha..$local_sha --redact --no-banner"

# New branch: commits not on origin
printf 'refs/heads/feat %s refs/heads/feat %s\n' "$local_sha" "$zero" | run_scan
assert_eq "new branch scans commits not on origin" "$(cat "$log")" \
  "git --log-opts=$local_sha --not --remotes=origin --redact --no-banner"

# Branch deletion: skip
printf 'refs/heads/feat %s refs/heads/feat %s\n' "$zero" "$remote_sha" | run_scan
assert_eq "branch deletion skips the scan" "$(cat "$log")" ""

# Two refs: both scanned
{
  printf 'refs/heads/a %s refs/heads/a %s\n' "$local_sha" "$remote_sha"
  printf 'refs/heads/b %s refs/heads/b %s\n' "$local_sha" "$zero"
} | run_scan
assert_eq "multiple refs scan each range" "$(cat "$log")" \
  "git --log-opts=$remote_sha..$local_sha --redact --no-banner
git --log-opts=$local_sha --not --remotes=origin --redact --no-banner"

# Fail closed: mise missing
assert_fail "fails closed when mise is missing" \
  env PATH="/usr/bin:/bin" HOME="$tmpdir" MISE="$tmpdir/missing-mise" \
  "$script" </dev/null

# Fail closed: gitleaks missing (mise stub execs whatever follows --)
rm -f "$stubdir/gitleaks"
assert_fail "fails closed when gitleaks is missing" \
  env PATH="$stubdir:/usr/bin:/bin" HOME="$tmpdir" MISE="$stubdir/mise" \
  "$script" <<EOF
refs/heads/feat $local_sha refs/heads/feat $remote_sha
EOF

exit "$fail"
