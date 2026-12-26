#!/usr/bin/env bash
# Tests for the project rules in .gitleaks.toml. Run: mise run test:tooling
set -euo pipefail

root=$(CDPATH='' cd -- "$(dirname "$0")/../.." && pwd)
fail=0
tmpdir=$(mktemp -d)
trap 'rm -rf "$tmpdir"' EXIT

# Built at runtime so this file holds no secret-shaped literal. Mixed
# characters: gitleaks ignores values made of one repeated character.
value=$(printf '%s%s%s%s' k7Rq 2mP9 xW4n B8vL)

scan() {
  gitleaks dir "$1" --config "$root/.gitleaks.toml" --no-banner --log-level error --exit-code 1 >/dev/null
}

expect() {
  local label="$1" want="$2" content="$3" dir
  dir=$(mktemp -d "$tmpdir/case.XXXX")
  printf '%s\n' "$content" >"$dir/sample.txt"
  if scan "$dir"; then got=clean; else got=leak; fi
  if [[ "$got" == "$want" ]]; then
    echo "  ✓ $label"
  else
    echo "  ✗ $label: got $got, want $want"
    fail=1
  fi
}

echo "gitleaks rules"
expect "env assignment is a leak" leak "API_SECRET=$value"
expect "quoted YAML value is a leak" leak "api_secret: \"$value\""
expect "unquoted YAML value is a leak" leak "API_SECRET: $value"
expect "Rust field type is not a leak" clean "    pub api_secret: SecretString,"
expect "Rust constructor is not a leak" clean "    api_secret: SecretString::from(raw),"

exit "$fail"
