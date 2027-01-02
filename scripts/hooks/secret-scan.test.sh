#!/usr/bin/env bash
# Tests for the warn-only pre-commit secret scan. Run: mise run test:tooling
# Needs trufflehog and lefthook from mise.toml (`mise install`).
set -euo pipefail

root=$(CDPATH='' cd -- "$(dirname "$0")/../.." && pwd)
check="$root/scripts/hooks/secret-scan-exclusions-check.sh"
fail=0

pass() { echo "  ✓ $1"; }
fail_msg() {
  echo "  ✗ $1"
  fail=1
}

for tool in trufflehog lefthook; do
  if ! command -v "$tool" >/dev/null 2>&1; then
    echo "  ✗ $tool not on PATH: run 'mise install'"
    exit 1
  fi
done

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# A GitHub-token-shaped value, made up at runtime so no key-shaped literal is ever in the repo.
fake_token() {
  printf 'ghp_%s' "$(LC_ALL=C tr -dc 'A-Za-z0-9' </dev/urandom 2>/dev/null | head -c 36)"
}

# A throwaway repo with the project's pre-commit hook config (the commit-msg part needs the project's
# node_modules, so only the pre-commit block of lefthook.yml is copied), the hook script and the given
# exclusion file, installed with `lefthook install` like `mise run setup` does.
new_repo() {
  local repo="$work/$1" exclusions="$2"
  mkdir -p "$repo/scripts/hooks"
  git -C "$repo" init -q
  git -C "$repo" config user.name test
  git -C "$repo" config user.email test@example.invalid
  git -C "$repo" config commit.gpgsign false
  git -C "$repo" commit -q --allow-empty -m init
  awk '/^pre-commit:/ { on = 1; print; next } /^[^[:space:]#]/ { on = 0 } on' "$root/lefthook.yml" >"$repo/lefthook.yml"
  cp "$root/scripts/hooks/secret-scan.sh" "$repo/scripts/hooks/"
  printf '%s' "$exclusions" >"$repo/.trufflehog-exclude-paths"
  (cd "$repo" && lefthook install >/dev/null)
  echo "$repo"
}

# Commits what is staged in $1 and prints the hook output; the exit status is git's.
commit() {
  git -C "$1" commit -q -m "test" 2>&1
}

echo "secret-scan hook"

repo=$(new_repo finding "")
printf 'token = %s\n' "$(fake_token)" >"$repo/config.txt"
git -C "$repo" add -A
if out=$(commit "$repo"); then
  pass "commit with a key-shaped value succeeds"
else
  fail_msg "commit with a key-shaped value succeeds: $out"
fi
if grep -q 'secret-scan: WARNING' <<<"$out" && grep -q 'Detector Type: Github' <<<"$out" && grep -q 'File: config.txt' <<<"$out"; then
  pass "key-shaped value produces a warning naming the detector and file"
else
  fail_msg "key-shaped value produces a warning: $out"
fi

repo=$(new_repo excluded $'# reason: test fixture of made-up tokens\n^fixtures/tokens\\.txt$\n')
mkdir -p "$repo/fixtures"
printf 'token = %s\n' "$(fake_token)" >"$repo/fixtures/tokens.txt"
git -C "$repo" add -A
if out=$(commit "$repo") && ! grep -q 'secret-scan:\|Detector Type' <<<"$out"; then
  pass "excluded path produces no warning"
else
  fail_msg "excluded path produces no warning: $out"
fi

repo=$(new_repo ignored "")
printf 'token = %s # trufflehog:ignore\n' "$(fake_token)" >"$repo/config.txt"
git -C "$repo" add -A
if out=$(commit "$repo") && ! grep -q 'secret-scan:\|Detector Type' <<<"$out"; then
  pass "line with trufflehog:ignore produces no warning"
else
  fail_msg "line with trufflehog:ignore produces no warning: $out"
fi

repo=$(new_repo unstaged "")
echo "clean" >"$repo/config.txt"
git -C "$repo" add -A
printf 'token = %s\n' "$(fake_token)" >"$repo/config.txt"
if out=$(commit "$repo") && ! grep -q 'Detector Type' <<<"$out"; then
  pass "scans the staged content, not unstaged edits"
else
  fail_msg "scans the staged content, not unstaged edits: $out"
fi

echo "exclusion file reasons"
if "$check" "$root/.trufflehog-exclude-paths" >/dev/null; then
  pass "every entry in .trufflehog-exclude-paths has a reason"
else
  fail_msg "every entry in .trufflehog-exclude-paths has a reason: $("$check" "$root/.trufflehog-exclude-paths")"
fi
printf '# header\n\n# reason: made-up tokens\n^a\\.txt$\n# reason: generated fixture\n^b\\.txt$\n' >"$work/ok"
if "$check" "$work/ok" >/dev/null; then pass "entries with reasons pass"; else fail_msg "entries with reasons pass"; fi
printf '# reason: made-up tokens\n^a\\.txt$\n^b\\.txt$\n' >"$work/shared"
if ! "$check" "$work/shared" >/dev/null; then pass "an entry sharing the previous entry's reason fails"; else fail_msg "an entry sharing the previous entry's reason fails"; fi
printf '# some comment\n^a\\.txt$\n' >"$work/noreason"
if ! "$check" "$work/noreason" >/dev/null; then pass "an entry without a reason fails"; else fail_msg "an entry without a reason fails"; fi
printf '# reason:\n^a\\.txt$\n' >"$work/empty"
if ! "$check" "$work/empty" >/dev/null; then pass "an empty reason fails"; else fail_msg "an empty reason fails"; fi
printf '# reason: made-up tokens\n\n^a\\.txt$\n' >"$work/gap"
if ! "$check" "$work/gap" >/dev/null; then pass "a reason separated by a blank line fails"; else fail_msg "a reason separated by a blank line fails"; fi

echo "offline and pinned"
if grep -q -- '--no-verification' "$root/scripts/hooks/secret-scan.sh" && grep -q -- '--no-update' "$root/scripts/hooks/secret-scan.sh"; then
  pass "scan makes no verification calls and no update check"
else
  fail_msg "scan makes no verification calls and no update check"
fi
# With no network at all (a new user + network namespace), the hook still finds the value. Where unprivileged
# namespaces are not allowed (some CI runners), only the flag check above runs.
if unshare -rn true 2>/dev/null; then
  repo=$(new_repo offline "")
  printf 'token = %s\n' "$(fake_token)" >"$repo/config.txt"
  git -C "$repo" add -A
  if out=$(unshare -rn git -C "$repo" commit -q -m test 2>&1) && grep -q 'Detector Type: Github' <<<"$out"; then
    pass "scan works with no network"
  else
    fail_msg "scan works with no network: $out"
  fi
else
  echo "  · no-network run skipped (unshare -rn not allowed here)"
fi
# The image version the CI secret-scan job runs (`version: <x.y.z>@sha256:…`).
ci_version=$(grep -oE 'version: [0-9]+\.[0-9]+\.[0-9]+@sha256' "$root/.github/workflows/ci.yml" | grep -oE '[0-9]+\.[0-9]+\.[0-9]+')
mise_version=$(grep -oE '^"aqua:trufflesecurity/trufflehog" = "[0-9.]+"' "$root/mise.toml" | grep -oE '[0-9]+\.[0-9]+\.[0-9]+')
if [ -n "$ci_version" ] && [ "$ci_version" = "$mise_version" ] && grep -qF "$ci_version" <<<"$(trufflehog --version 2>&1)"; then
  pass "mise pins the TruffleHog version CI uses ($ci_version)"
else
  fail_msg "mise pins the TruffleHog version CI uses (ci: '$ci_version', mise: '$mise_version', installed: $(trufflehog --version 2>&1))"
fi

exit "$fail"
