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
# The Rust samples below would trip the non-Rust rule in this .sh file.
field=$(printf '%s_%s' api secret)

scan() {
  gitleaks dir "$1" --config "$root/.gitleaks.toml" --no-banner --log-level error --exit-code 1 >/dev/null
}

expect() {
  local label="$1" want="$2" content="$3" file="${4:-sample.txt}" dir
  dir=$(mktemp -d "$tmpdir/case.XXXX")
  printf '%s\n' "$content" >"$dir/$file"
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
expect "Rust state field is not a leak" clean "    $field: ApiSecretState," sample.rs
expect "Rust let binding is not a leak" clean "    let $field = bootstrap_$field(&config)?;" sample.rs
expect "Rust module re-export is not a leak" clean "pub use $field::{ApiSecretState, bootstrap_$field};" sample.rs
expect "Rust string literal is a leak" leak "    let api_secret = \"$value\";" sample.rs
expect "Rust field set to a literal is a leak" leak "    api_secret: \"$value\".into()," sample.rs
expect "env assignment in a Rust string is a leak" leak "    let env = \"API_SECRET=$value\";" sample.rs
expect "env assignment in a .env-style file is still a leak" leak "API_SECRET=$value" sample.env

expect "RFC 6455 sample WebSocket key is not a leak" clean "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==" sample.rs
expect "other WebSocket key is a leak" leak "Sec-WebSocket-Key: ${value}Zx3Q==" sample.rs

exit "$fail"
